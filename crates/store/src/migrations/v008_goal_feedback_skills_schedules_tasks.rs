use rusqlite::Transaction;

use crate::migrations::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

/// Migration v008 (Goal Phase 1-3):
/// - Adds `feedback_reports`, `telemetry_events`, `schedule_jobs`, `schedule_runs`,
///   `todo_items`, `work_tasks`, `version_milestones` tables.
/// - Extends `conversations` with `tags_json` and `scenario_presets` with Skill Library columns.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS feedback_reports (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT NOT NULL,
            error_code TEXT,
            source_file TEXT,
            source_line INTEGER,
            module_path TEXT,
            run_id TEXT,
            conversation_id TEXT,
            tags_json TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL DEFAULT 'open',
            platform TEXT NOT NULL DEFAULT '',
            app_version TEXT NOT NULL DEFAULT '',
            diagnostics_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_feedback_status_created
            ON feedback_reports (status, created_at DESC);

        CREATE TABLE IF NOT EXISTS telemetry_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event TEXT NOT NULL,
            error_code TEXT,
            source_file TEXT,
            source_line INTEGER,
            module_path TEXT,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            tokens INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_telemetry_created
            ON telemetry_events (created_at DESC);

        CREATE INDEX IF NOT EXISTS idx_telemetry_error_code
            ON telemetry_events (error_code, source_file, source_line);

        CREATE TABLE IF NOT EXISTS schedule_jobs (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            prompt TEXT NOT NULL,
            skill_id TEXT,
            role_id TEXT,
            conversation_id TEXT,
            model TEXT,
            trigger_json TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            tags_json TEXT NOT NULL DEFAULT '[]',
            next_run_at TEXT,
            last_run_at TEXT,
            last_status TEXT,
            run_count INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS schedule_runs (
            id TEXT PRIMARY KEY,
            job_id TEXT NOT NULL,
            run_id TEXT,
            status TEXT NOT NULL,
            summary TEXT NOT NULL DEFAULT '',
            error_code TEXT,
            started_at TEXT NOT NULL,
            finished_at TEXT,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY(job_id) REFERENCES schedule_jobs(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_schedule_runs_job_started
            ON schedule_runs (job_id, started_at DESC);

        CREATE TABLE IF NOT EXISTS todo_items (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            done INTEGER NOT NULL DEFAULT 0,
            priority TEXT NOT NULL DEFAULT 'medium',
            tags_json TEXT NOT NULL DEFAULT '[]',
            due_at TEXT,
            linked_task_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS work_tasks (
            id TEXT PRIMARY KEY,
            parent_id TEXT,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'todo',
            assigned_role TEXT,
            tags_json TEXT NOT NULL DEFAULT '[]',
            acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',
            evidence_refs_json TEXT NOT NULL DEFAULT '[]',
            linked_run_id TEXT,
            progress_pct INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_work_tasks_parent
            ON work_tasks (parent_id, updated_at DESC);

        CREATE TABLE IF NOT EXISTS version_milestones (
            version TEXT PRIMARY KEY,
            tag TEXT NOT NULL,
            title TEXT NOT NULL,
            summary TEXT NOT NULL,
            released_at TEXT NOT NULL,
            changes_json TEXT NOT NULL DEFAULT '[]'
        );",
    )
    .db()?;

    if !table_has_column(tx, "conversations", "tags_json")? {
        tx.execute(
            "ALTER TABLE conversations ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
            [],
        )
        .db()?;
    }

    let preset_cols: &[(&str, &str)] = &[
        ("category", "TEXT NOT NULL DEFAULT 'general'"),
        ("tags_json", "TEXT NOT NULL DEFAULT '[]'"),
        ("version", "TEXT NOT NULL DEFAULT '1.0.0'"),
        ("recommended_role", "TEXT"),
        ("allowed_tools_json", "TEXT NOT NULL DEFAULT '[]'"),
        ("checklist_json", "TEXT NOT NULL DEFAULT '[]'"),
        ("usage_count", "INTEGER NOT NULL DEFAULT 0"),
        ("updated_at", "TEXT NOT NULL DEFAULT ''"),
    ];
    for (col, ddl) in preset_cols {
        if !table_has_column(tx, "scenario_presets", col)? {
            tx.execute(
                &format!("ALTER TABLE scenario_presets ADD COLUMN {col} {ddl}"),
                [],
            )
            .db()?;
        }
    }

    Ok(())
}
