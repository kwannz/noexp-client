//! Goal Phase 3 command dispatch: TodoList, Hierarchical Work TaskList (with bottom-up
//! progress rollup & cycle guard), and Version Milestones.

use chrono::Utc;
use serde_json::Value;

use kernel::{
    AppError, AppResult, Command, TodoItem, TodoPriority, VersionMilestone, WorkTaskItem,
    WorkTaskStatus,
};

use crate::wiring::AppContext;

impl AppContext {
    #[allow(clippy::result_large_err)]
    pub async fn try_dispatch_tasks(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::ListTodos { include_done, tag } => Ok(self
                .list_todos(include_done.unwrap_or(true), tag.as_deref())
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveTodo { todo } => Ok(self
                .save_todo(todo)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteTodo { todo_id } => Ok(self
                .delete_todo(&todo_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListWorkTasks {
                status,
                assigned_role,
                tag,
            } => Ok(self
                .list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveWorkTask { task } => Ok(self
                .save_work_task(task)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteWorkTask { task_id } => Ok(self
                .delete_work_task(&task_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    // --- TodoList ---

    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        self.store.list_todos(include_done, tag)
    }

    pub fn list_todos_filtered(
        &self,
        include_done: bool,
        tag: Option<&str>,
        priority: Option<TodoPriority>,
    ) -> AppResult<Vec<TodoItem>> {
        let mut items = self.store.list_todos(include_done, tag)?;
        if let Some(p) = priority {
            items.retain(|t| t.priority == p);
        }
        Ok(items)
    }

    pub fn save_todo(&self, todo: TodoItem) -> AppResult<TodoItem> {
        if todo.title.trim().is_empty() {
            return Err(AppError::InvalidInput("Todo title cannot be empty".to_string()));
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

    pub fn toggle_todo(&self, todo_id: &str, done: bool) -> AppResult<TodoItem> {
        let trimmed = todo_id.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput("Todo ID cannot be empty".to_string()));
        }
        let mut item = self
            .store
            .list_todos(true, None)?
            .into_iter()
            .find(|t| t.id == trimmed)
            .ok_or_else(|| AppError::NotFound(format!("Todo item not found: {trimmed}")))?;
        item.done = done;
        let updated = self.store.save_todo(&item)?;
        tracing::info!(
            module = "TSK",
            code = "TSK-002",
            todo_id = %updated.id,
            done = updated.done,
            "Toggled todo item status"
        );
        Ok(updated)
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
            return Err(AppError::InvalidInput("Work task title cannot be empty".to_string()));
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

    pub fn update_work_task_status(
        &self,
        task_id: &str,
        status: WorkTaskStatus,
        additional_evidence_refs: Option<Vec<String>>,
        explicit_verified: bool,
    ) -> AppResult<WorkTaskItem> {
        let mut existing = self.store.get_work_task(task_id)?;
        existing.status = status;
        if let Some(extra) = additional_evidence_refs {
            for r in extra {
                let cleaned = r.trim().to_string();
                if !cleaned.is_empty() && !existing.evidence_refs.contains(&cleaned) {
                    existing.evidence_refs.push(cleaned);
                }
            }
        }
        if status == WorkTaskStatus::Done
            && !existing.acceptance_criteria.is_empty()
            && existing.evidence_refs.is_empty()
            && explicit_verified
        {
            existing.evidence_refs.push("verified:explicit".to_string());
        }
        let updated = self.store.save_work_task(&existing)?;
        tracing::info!(
            module = "TSK",
            code = "TSK-011",
            task_id = %updated.id,
            status = ?updated.status,
            progress_pct = updated.progress_pct,
            "Updated work task status and rolled up ancestor progress"
        );
        Ok(updated)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        self.store.delete_work_task(task_id)
    }

    // --- Version Milestones (Idempotent Default Seeding + SemVer Validation) ---

    pub fn list_seeded_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        let existing = self.store.list_version_milestones()?;
        let existing_versions: Vec<String> =
            existing.iter().map(|m| m.version.clone()).collect();
        for def in default_version_milestones() {
            if !existing_versions.iter().any(|v| v == &def.version) {
                let _saved = self.store.save_version_milestone(&def)?;
            }
        }
        self.store.list_version_milestones()
    }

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
            code = "VER-001",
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
            "Invalid version tag '{tag}': expected semantic version like v0.3.0"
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
            "Invalid version tag '{tag}': expected vMAJOR.MINOR.PATCH (e.g. v0.3.0)"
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

fn default_version_milestones() -> Vec<VersionMilestone> {
    vec![
        VersionMilestone {
            version: "0.1.0".to_string(),
            tag: "v0.1.0".to_string(),
            title: "Core Architecture & Release Baseline (Stages 0–4)".to_string(),
            summary: "8-crate clean workspace, ts-rs single-source bindings, unified Ask gate, layered context compaction, OpenSSH driver, and 78/86 repair ledger closed.".to_string(),
            released_at: "2026-11-30T18:00:00Z".to_string(),
            changes: vec![
                "8-crate workspace with strict Rule 1-4 boundaries and 8/8 ENFORCED pnpm check".to_string(),
                "ts-rs single-source IPC bindings (0 bigint) and thin HTTP/Tauri dual shells".to_string(),
                "Unified Ask approval gate, layered context compaction, and OpenSSH direct driver".to_string(),
            ],
        },
        VersionMilestone {
            version: "0.2.0".to_string(),
            tag: "v0.2.0".to_string(),
            title: "Complete Agent Platform (Stages 5–7, 86/86 Ledger Closed)".to_string(),
            summary: "ego lite browser, Memory Palaces hybrid recall, 5 built-in roles with verifier, MCP stdio plugin host, user guard rules, telemetry/diagnose, and real macOS app bundle.".to_string(),
            released_at: "2026-11-30T21:00:00Z".to_string(),
            changes: vec![
                "ego lite browser automation and physically isolated Memory Palaces with 1-click Undo".to_string(),
                "Multi-agent delegation with independent verifier, MCP stdio plugin host, and user guard rules".to_string(),
                "86/86 fix-ledger issues closed with verified macOS noexp.app bundle and dual-shell parity".to_string(),
            ],
        },
        VersionMilestone {
            version: "0.3.0".to_string(),
            tag: "v0.3.0".to_string(),
            title: "Cross-Platform Hardening, Skills, Scheduler Loop & Task Metrics".to_string(),
            summary: "3-OS CI & Web shell unlock/resync, #[track_caller] error localization & monitor dashboard, 8 domain Skills + multi-tags, 5-field Cron scheduler loop, 3 specialist roles, and Todo/TaskList + LOC/reuse metrics.".to_string(),
            released_at: "2026-12-01T08:00:00Z".to_string(),
            changes: vec![
                "3-OS CI, Web access_code unlock + system:lagged SSE resync, and isolated /__preview_sandbox".to_string(),
                "#[track_caller] file:line error diagnostics, sanitized feedback forwarding, and live monitor dashboard".to_string(),
                "8 curated domain Skills, zero-dep 5-field Cron + Tokio scheduler loop, and 3 specialist roles".to_string(),
                "TodoList, hierarchical TaskList with bottom-up progress rollup, and real-time LOC/reuse/completeness scanner".to_string(),
            ],
        },
        VersionMilestone {
            version: "0.4.0".to_string(),
            tag: "v0.4.0".to_string(),
            title: "Local Code Workspace, 4-Tier Permissions, Anti-Hallucination Grounding & Plan-First Workflows".to_string(),
            summary: "T3 Code-inspired Git Worktree/Diff/non-destructive Checkpoint workspace, managed streaming local terminal (<1s cancel), 4-tier permission sandbox + Shift+Tab + AllowSessionPrefix, code-level Read-Before-Edit & Completion Gate Grounding, Plan-First workflow state machine, and unified 7-kind real-time background task center.".to_string(),
            released_at: "2026-12-01T09:30:00Z".to_string(),
            changes: vec![
                "Local project workspace with isolated Git Worktree, unified Diff, non-destructive Git Checkpoint/Rollback, and claude/codex CLI probing".to_string(),
                "Managed local terminal with real-time dual-shell streaming, <1s process-group cancel, and oversized output offloading".to_string(),
                "4-tier permission sandbox (Plan/Supervised/AutoEdit/Auto), token-level Fixed redlines, Shift+Tab toggle, and AllowSessionPrefix memory".to_string(),
                "Code-level Grounding Trio (RunGroundingLedger, Read-Before-Edit GRD-040, Grounded Completion Gate + CLAUDE.md/AGENTS.md anchoring)".to_string(),
                "Plan-First staged workflow with auto Turn Checkpoint, governed Verify step execution, and unified 7-kind real-time Background Tasks center".to_string(),
            ],
        },
    ]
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
        "运营" | "營運" | "运营专家" | "營運專家" | "运维" | "运维专家" | "operations-specialist" => {
            "operations_specialist".to_string()
        }
        _ => raw.trim().to_string(),
    }
}
