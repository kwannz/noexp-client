use chrono::Utc;
use rusqlite::{params, Connection, Transaction};

use crate::DbResultExt;
use kernel::{AppError, AppResult};

mod v001_initial;
mod v002_run_trace;
mod v003_offloaded_refs_conversation;
mod v004_preset_versioning;
mod v005_loop_context_ssh;
mod v006_palaces_browser_caps;
mod v007_plugins_rules_roles;
mod v008_feedback_skills_schedules_tasks;
mod v009_workspace_permissions_workflows;
mod v010_run_lifecycle;
mod v011_drop_legacy_ssh_profiles;
mod v012_schedule_timeout;
mod v013_hook_approvals;
mod v014_model_routing_plan;
mod v015_conversation_browser_space;
mod v016_prompt_fanout;
mod v017_message_queue;
mod v018_modes_and_skill_approvals;
mod v019_recent_workspaces;
mod v020_terra_gateway;
mod v021_memory_keyword_search;
mod v022_workspace_creation_pending;
mod v023_related_chats;
mod v024_workspace_creation_token;
mod v025_abandoned_workspace_receipts;
mod v026_run_trace_order;
mod v027_chat_drafts;
mod v028_schedule_model;
mod v029_fanout_reported_usage;
mod v030_model_directory;
mod v032_ssh_remote_dir;
mod v040_conversation_ssh_host;
mod v043_group_bots;
mod v044_drop_rolling_summary;
mod v045_run_request_usage;
mod v047_run_items;
mod v048_delete_seed_skills;
mod v049_request_cache_key;
mod v050_compaction_settings;
mod v051_drop_balance_usd;
mod v052_schedule_versions;

pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub apply: fn(&Transaction<'_>) -> AppResult<()>,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        apply: v001_initial::apply,
    },
    Migration {
        version: 2,
        name: "run_trace",
        apply: v002_run_trace::apply,
    },
    Migration {
        version: 3,
        name: "offloaded_refs_conversation",
        apply: v003_offloaded_refs_conversation::apply,
    },
    Migration {
        version: 4,
        name: "preset_versioning",
        apply: v004_preset_versioning::apply,
    },
    Migration {
        version: 5,
        name: "loop_context_ssh",
        apply: v005_loop_context_ssh::apply,
    },
    Migration {
        version: 6,
        name: "palaces_browser_caps",
        apply: v006_palaces_browser_caps::apply,
    },
    Migration {
        version: 7,
        name: "plugins_rules_roles",
        apply: v007_plugins_rules_roles::apply,
    },
    Migration {
        version: 8,
        name: "feedback_skills_schedules_tasks",
        apply: v008_feedback_skills_schedules_tasks::apply,
    },
    Migration {
        version: 9,
        name: "workspace_permissions_workflows",
        apply: v009_workspace_permissions_workflows::apply,
    },
    Migration {
        version: 10,
        name: "run_lifecycle",
        apply: v010_run_lifecycle::apply,
    },
    Migration {
        version: 11,
        name: "drop_legacy_ssh_profiles",
        apply: v011_drop_legacy_ssh_profiles::apply,
    },
    Migration {
        version: 12,
        name: "schedule_timeout",
        apply: v012_schedule_timeout::apply,
    },
    Migration {
        version: 13,
        name: "hook_approvals",
        apply: v013_hook_approvals::apply,
    },
    Migration {
        version: 14,
        name: "model_routing_plan",
        apply: v014_model_routing_plan::apply,
    },
    Migration {
        version: 15,
        name: "conversation_browser_space",
        apply: v015_conversation_browser_space::apply,
    },
    Migration {
        version: 16,
        name: "prompt_fanout",
        apply: v016_prompt_fanout::apply,
    },
    Migration {
        version: 17,
        name: "message_queue",
        apply: v017_message_queue::apply,
    },
    Migration {
        version: 18,
        name: "modes_and_skill_approvals",
        apply: v018_modes_and_skill_approvals::apply,
    },
    Migration {
        version: 19,
        name: "recent_workspaces",
        apply: v019_recent_workspaces::apply,
    },
    Migration {
        version: 20,
        name: "terra_gateway",
        apply: v020_terra_gateway::apply,
    },
    Migration {
        version: 21,
        name: "memory_keyword_search",
        apply: v021_memory_keyword_search::apply,
    },
    Migration {
        version: 22,
        name: "workspace_creation_pending",
        apply: v022_workspace_creation_pending::apply,
    },
    Migration {
        version: 23,
        name: "related_chats",
        apply: v023_related_chats::apply,
    },
    Migration {
        version: 24,
        name: "workspace_creation_token",
        apply: v024_workspace_creation_token::apply,
    },
    Migration {
        version: 25,
        name: "abandoned_workspace_receipts",
        apply: v025_abandoned_workspace_receipts::apply,
    },
    Migration {
        version: 26,
        name: "run_trace_order",
        apply: v026_run_trace_order::apply,
    },
    Migration {
        version: 27,
        name: "chat_drafts",
        apply: v027_chat_drafts::apply,
    },
    Migration {
        version: 28,
        name: "schedule_model",
        apply: v028_schedule_model::apply,
    },
    Migration {
        version: 29,
        name: "fanout_reported_usage",
        apply: v029_fanout_reported_usage::apply,
    },
    Migration {
        version: 30,
        name: "model_directory",
        apply: v030_model_directory::apply,
    },
    Migration {
        version: 32,
        name: "ssh_remote_dir",
        apply: v032_ssh_remote_dir::apply,
    },
    Migration {
        version: 40,
        name: "conversation_ssh_host",
        apply: v040_conversation_ssh_host::apply,
    },
    // Number assigned by the integration line's reservation table (v027-v042 are taken or parked).
    Migration {
        version: 43,
        name: "group_bots",
        apply: v043_group_bots::apply,
    },
    Migration {
        version: 44,
        name: "drop_rolling_summary",
        apply: v044_drop_rolling_summary::apply,
    },
    Migration {
        version: 45,
        name: "run_request_usage",
        apply: v045_run_request_usage::apply,
    },
    // v046 is reserved for pi's context_edit (P4, mute moved onto it).
    Migration {
        version: 47,
        name: "run_items",
        apply: v047_run_items::apply,
    },
    Migration {
        version: 48,
        name: "delete_seed_skills",
        apply: v048_delete_seed_skills::apply,
    },
    Migration {
        version: 49,
        name: "request_cache_key",
        apply: v049_request_cache_key::apply,
    },
    Migration {
        version: 50,
        name: "compaction_settings",
        apply: v050_compaction_settings::apply,
    },
    Migration {
        version: 51,
        name: "drop_balance_usd",
        apply: v051_drop_balance_usd::apply,
    },
    Migration {
        version: 52,
        name: "schedule_versions",
        apply: v052_schedule_versions::apply,
    },
];

pub const LATEST_SCHEMA_VERSION: u32 = 52;

/// Reserved or unallocated migration version numbers (historical gaps and parked branches).
/// Active migrations in `MIGRATIONS` must never collide with these versions; new migrations
/// take the next free number above `LATEST_SCHEMA_VERSION`.
#[cfg(test)]
const RESERVED_MIGRATION_VERSIONS: &[(u32, &str)] = &[
    (31, "unallocated gap"),
    (33, "unallocated gap"),
    (34, "M9-01 remote_devices (parked)"),
    (35, "M9-01 run_origin (parked)"),
    (36, "M10-01 team_projects (parked)"),
    (37, "M10-01 team_ownership (parked)"),
    (38, "M10-01 pending_memories (parked)"),
    (39, "M10-01 offloaded_refs_workspace_root (parked)"),
    (41, "M9-01 schedule_job_origin (parked)"),
    (42, "M9-01 queued_message_origin (parked)"),
    (46, "P4 context_edits (reserved)"),
];

/// Ensures `schema_migrations` exists and applies every migration whose version is not yet
/// recorded, in ascending version order, each in its own transaction (PAR-02). A migration
/// merged in from another branch with a lower number than the database's highest recorded
/// version still runs. Returns the highest recorded version.
pub fn run_migrations(conn: &mut Connection) -> AppResult<u32> {
    renumber_recorded(conn, RENUMBERED)?;
    run_migration_list(conn, MIGRATIONS)
}

/// Migrations a branch recorded under another number before a merge renumbered them:
/// `(recorded version, name, version today)`. CREAO-16's `schedule_versions` was v049 on the
/// CREAO branch; main had already used v049 for `request_cache_key` (CREAO-INT-01).
const RENUMBERED: &[(u32, &str, u32)] = &[(49, "schedule_versions", 52)];

/// CREAO-INT-04: moves each renumbered migration's record to its number today, so it is not
/// applied twice and the migration that owns its old number still runs. A record whose new
/// number is already taken is left as it is.
fn renumber_recorded(conn: &Connection, renumbered: &[(u32, &str, u32)]) -> AppResult<()> {
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations')",
            [],
            |row| row.get(0),
        )
        .db()?;
    if !has_table {
        return Ok(());
    }
    for (old, name, new) in renumbered {
        conn.execute(
            "UPDATE schema_migrations SET version = ?3 WHERE version = ?1 AND name = ?2
               AND NOT EXISTS (SELECT 1 FROM schema_migrations WHERE version = ?3)",
            params![old, name, new],
        )
        .db()?;
    }
    Ok(())
}

fn run_migration_list(conn: &mut Connection, migrations: &[Migration]) -> AppResult<u32> {
    let mut versions: Vec<u32> = migrations.iter().map(|m| m.version).collect();
    versions.sort_unstable();
    if let Some(pair) = versions.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(AppError::bug(
            "STO-043",
            format!("two migrations share version {}", pair[0]),
            file!(),
            line!(),
        ));
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )
    .db()?;

    let applied: std::collections::HashSet<u32> = {
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations").db()?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0)).db()?;
        rows.map(|row| row.db().map(|v| u32::try_from(v).unwrap_or(0)))
            .collect::<AppResult<_>>()?
    };
    let mut pending: Vec<&Migration> = migrations
        .iter()
        .filter(|m| !applied.contains(&m.version))
        .collect();
    pending.sort_by_key(|m| m.version);
    for migration in pending {
        let tx = conn.transaction().db()?;
        (migration.apply)(&tx)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            params![migration.version, migration.name, Utc::now().to_rfc3339()],
        )
        .db()?;
        tx.commit().db()?;
    }

    current_schema_version(conn)
}

pub fn current_schema_version(conn: &Connection) -> AppResult<u32> {
    let version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .db()?;
    Ok(u32::try_from(version.max(0)).unwrap_or(0))
}

pub(crate) fn table_has_column(
    conn: &Connection,
    table: &str,
    column_name: &str,
) -> AppResult<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&sql).db()?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1)).db()?;
    for col in cols {
        if col.db()? == column_name {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_reservations;
