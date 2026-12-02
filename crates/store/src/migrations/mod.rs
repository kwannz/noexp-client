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
];

pub const LATEST_SCHEMA_VERSION: u32 = 43;

/// Ensures `schema_migrations` exists and applies every migration whose version is not yet
/// recorded, in ascending version order, each in its own transaction (PAR-02). A migration
/// merged in from another branch with a lower number than the database's highest recorded
/// version still runs. Returns the highest recorded version.
pub fn run_migrations(conn: &mut Connection) -> AppResult<u32> {
    run_migration_list(conn, MIGRATIONS)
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
mod tests {
    use rusqlite::Connection;
    use tempfile::tempdir;

    use super::*;
    use crate::SqliteStore;
    use kernel::Store;

    /// PAR-02: a database that already recorded a higher version must still get a migration
    /// that was merged in later with a lower number.
    #[test]
    fn a_migration_merged_below_the_recorded_version_still_runs() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("merged.db");
        let mut conn = Connection::open(&db).expect("create database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().filter(|entry| entry.version != 32) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        assert!(!table_has_column(&conn, "ssh_hosts", "remote_dir").unwrap());

        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        assert!(
            table_has_column(&conn, "ssh_hosts", "remote_dir").unwrap(),
            "v032 must run"
        );
        let applied: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 32",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(applied, 1);
        // Running again applies nothing twice.
        assert_eq!(
            run_migrations(&mut conn).expect("rerun"),
            LATEST_SCHEMA_VERSION
        );
    }

    /// PAR-02: two migrations with one version number would make "applied" ambiguous.
    #[test]
    fn a_migration_list_that_repeats_a_version_is_refused_before_anything_runs() {
        fn add_marker(tx: &rusqlite::Transaction<'_>) -> AppResult<()> {
            tx.execute_batch("CREATE TABLE marker (id INTEGER);").db()
        }
        let list = [
            Migration {
                version: 1,
                name: "first",
                apply: add_marker,
            },
            Migration {
                version: 1,
                name: "second",
                apply: add_marker,
            },
        ];
        let mut conn = Connection::open_in_memory().expect("memory db");
        let err = run_migration_list(&mut conn, &list).expect_err("duplicate versions");
        assert_eq!(err.code(), "STO-043");
        assert!(!table_has_column(&conn, "marker", "id").unwrap());
    }

    #[test]
    fn upgrade_corrects_explicit_schedule_models_and_preserves_past_runs_and_messages() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("schedules.db");
        let mut conn = Connection::open(&db).expect("create v026 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 26) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply historical migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        conn.execute("INSERT INTO global_config
                (id, gateway_base_url, api_key, global_user_rules, balance_usd, default_model, max_self_heal_retries)
                VALUES (1, ?1, '', '', 0, ?2, 0)", [kernel::DEFAULT_GATEWAY_URL, kernel::DEFAULT_MODEL_ID])
            .expect("existing config");
        let workspace = dir.path().join("bound-project");
        std::fs::create_dir(&workspace).expect("create real bound directory");
        let workspace = workspace.to_str().expect("temporary workspace path");
        conn.execute("INSERT INTO conversations(id, title, active_model, workspace_root, created_at, updated_at)
                VALUES ('chat', 'Earlier chat', ?1, ?2, '2026-01-01', '2026-01-02')",
                [kernel::DEFAULT_MODEL_ID, workspace]).expect("existing bound conversation");
        conn.execute_batch(r#"
            INSERT INTO message_nodes(id, conversation_id, role, model, content, created_at)
                VALUES ('reply', 'chat', 'assistant', 'earlier-model', 'Historical response', '2026-01-01');
            INSERT INTO schedule_jobs(id, name, prompt, model, trigger_json, conversation_id, updated_at)
                VALUES ('old', 'Work', 'Read the project', 'earlier-model', '{"kind":"interval","secs":3600}', 'chat', '2026-01-02'),
                       ('inherit', 'Inherit', 'Use default', NULL, '{"kind":"interval","secs":3600}', NULL, '2026-01-02');
            INSERT INTO schedule_runs(id, job_id, run_id, status, summary, started_at)
                VALUES ('previous', 'old', 'run-123', 'completed', 'Earlier success', '2026-01-01');
        "#).expect("historical job, workspace, run, and message");
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("upgrade store");
        let job = store.get_schedule_job("old").expect("upgraded job");
        assert_eq!(job.model.as_deref(), Some(kernel::DEFAULT_MODEL_ID));
        assert_eq!(job.prompt, "Read the project");
        assert_eq!(job.updated_at, "2026-01-02");
        assert_eq!(job.conversation_id.as_deref(), Some("chat"));
        assert_eq!(
            store
                .get_conversation("chat")
                .unwrap()
                .workspace_root
                .as_deref(),
            Some(workspace)
        );
        assert_eq!(store.get_schedule_job("inherit").unwrap().model, None);
        assert_eq!(
            store.get_message_node("reply").unwrap().model.as_deref(),
            Some("earlier-model")
        );
        let records = store
            .list_schedule_runs(Some("old"), 10)
            .expect("run history");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].run_id.as_deref(), Some("run-123"));
        assert_eq!(records[0].summary, "Earlier success");
        assert!(store.get_config().unwrap().gateway_migration_notice);
        let mut unsupported = job.clone();
        unsupported.model = Some("earlier-model".into());
        assert_eq!(
            store.save_schedule_job(&unsupported).unwrap_err().code(),
            "MDL-001"
        );
        assert_eq!(
            store.get_schedule_job("old").unwrap().model.as_deref(),
            Some(kernel::DEFAULT_MODEL_ID)
        );
    }

    #[test]
    fn legacy_unversioned_db_upgrades_cleanly_and_records_schema_migrations() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("legacy.db");

        // Simulate a legacy pre-A-09 database without `schema_migrations`,
        // without `reasoning_duration_ms`, and without `run_trace`.
        {
            let conn = Connection::open(&db_path).expect("open raw legacy db");
            conn.execute_batch(
                "
                CREATE TABLE conversations (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    active_model TEXT NOT NULL,
                    preset_id TEXT,
                    root_message_id TEXT,
                    rolling_summary TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE message_nodes (
                    id TEXT PRIMARY KEY,
                    conversation_id TEXT NOT NULL,
                    parent_id TEXT,
                    children_ids_json TEXT NOT NULL DEFAULT '[]',
                    active_child_id TEXT,
                    role TEXT NOT NULL,
                    model TEXT,
                    content TEXT NOT NULL,
                    reasoning TEXT,
                    muted_from_context INTEGER NOT NULL DEFAULT 0,
                    attachments_json TEXT NOT NULL DEFAULT '[]',
                    token_usage_json TEXT,
                    created_at TEXT NOT NULL
                );
                INSERT INTO conversations (id, title, active_model, created_at, updated_at)
                VALUES ('c-legacy', 'Old Chat', 'gpt-4.1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO message_nodes (id, conversation_id, role, content, created_at)
                VALUES ('m-legacy', 'c-legacy', 'user', 'preserved legacy prompt', '2026-01-01T00:00:00Z');
                ",
            )
            .expect("seed legacy schema");
        }

        let store = SqliteStore::open(&db_path).expect("upgrade legacy db");
        assert_eq!(
            store.schema_version().expect("schema version"),
            LATEST_SCHEMA_VERSION
        );

        let conv = store
            .get_conversation("c-legacy")
            .expect("legacy conv preserved");
        assert_eq!(conv.title, "Old Chat");
        assert_eq!(
            store
                .get_tree_view("c-legacy")
                .expect("upgraded tree")
                .draft,
            kernel::StoredChatDraft::default()
        );
        let node = store
            .get_message_node("m-legacy")
            .expect("legacy msg preserved");
        assert_eq!(node.content, "preserved legacy prompt");
        assert_eq!(node.reasoning_duration_ms, None);

        // Re-opening must be idempotent.
        drop(store);
        let reopened = SqliteStore::open(&db_path).expect("reopen upgraded db");
        assert_eq!(
            reopened.schema_version().expect("reopened version"),
            LATEST_SCHEMA_VERSION
        );
        let applied = reopened.applied_migrations().expect("applied list");
        assert_eq!(applied.len(), MIGRATIONS.len());

        // v005: verify token_count persistence, compaction_segments restore & model_calibration CRUD
        assert!(
            node.token_count > 0,
            "legacy message must compute token_count"
        );
        let seg = reopened
            .save_compaction_segment(&kernel::CompactionSegment {
                id: "seg-1".to_string(),
                conversation_id: "c-legacy".to_string(),
                level: kernel::CompactionLevel::SegmentSummary,
                start_message_id: "m-legacy".to_string(),
                end_message_id: "m-legacy".to_string(),
                message_count: 1,
                original_tokens: 400,
                compacted_tokens: 80,
                saved_tokens: 320,
                summary_text: "Summary of turn 1".to_string(),
                restored: false,
                created_at: String::new(),
            })
            .expect("save compaction segment");
        assert_eq!(seg.saved_tokens, 320);
        let budget = reopened
            .get_tree_view("c-legacy")
            .expect("tree view")
            .budget;
        assert_eq!(budget.compacted_saved_tokens, 320);
        assert_eq!(budget.active_compactions_count, 1);

        let restored = reopened
            .set_compaction_segment_restored("c-legacy", "seg-1", true)
            .expect("restore segment");
        assert!(restored.restored);
        let budget_after = reopened
            .get_tree_view("c-legacy")
            .expect("tree view after restore")
            .budget;
        assert_eq!(budget_after.compacted_saved_tokens, 0);
        assert_eq!(budget_after.active_compactions_count, 0);

        let cal = reopened
            .upsert_model_calibration(&kernel::ModelCalibration {
                model_id: "gpt-4.1".to_string(),
                factor: 1.15,
                sample_count: 3,
                updated_at: String::new(),
            })
            .expect("upsert calibration");
        assert!((cal.factor - 1.15).abs() < 1e-6);
        let loaded_cal = reopened
            .get_model_calibration("gpt-4.1")
            .expect("get calibration")
            .expect("calibration exists");
        assert_eq!(loaded_cal.sample_count, 3);

        // v006: verify palaces, mounts, site permissions, capabilities & conversation browser state
        let palace = reopened
            .save_palace(&kernel::PalaceConfig {
                id: "palace-work".to_string(),
                name: "Work".to_string(),
                backend: kernel::MemoryBackendKind::EmbeddedSqlite,
                external_url: None,
                external_api_key: None,
                has_external_api_key: false,
                chunk_size: 800,
                chunk_overlap: 120,
                updated_at: String::new(),
            })
            .expect("save palace");
        assert_eq!(palace.id, "palace-work");
        let mounts = reopened
            .set_conversation_palaces("c-legacy", &[palace.id.clone()])
            .expect("mount palace");
        assert_eq!(mounts.len(), 1);
        let perm = reopened
            .grant_site_permission("c-legacy", "https://Example.COM")
            .expect("grant site perm");
        assert_eq!(perm.origin, "https://example.com");
        let cap = reopened
            .grant_conversation_capability("c-legacy", kernel::CapabilityKind::Browser)
            .expect("grant capability");
        assert_eq!(cap.capability, kernel::CapabilityKind::Browser);
        let updated_conv = reopened
            .update_conversation_browser_state(
                "c-legacy",
                Some(Some("profile-clean")),
                Some(kernel::BrowserControlState::HandedOff),
                Some(Some("space-legacy-1")),
            )
            .expect("update browser state");
        assert_eq!(
            updated_conv.browser_profile_id.as_deref(),
            Some("profile-clean")
        );
        assert_eq!(
            updated_conv.browser_control_state,
            kernel::BrowserControlState::HandedOff
        );
        assert_eq!(
            updated_conv.browser_space_id.as_deref(),
            Some("space-legacy-1")
        );

        // v007: verify plugins, user rules/exceptions, custom roles & telemetry config CRUD
        let plugin = reopened
            .upsert_plugin(&kernel::PluginRecord {
                manifest: kernel::PluginManifest {
                    id: "demo-mcp".to_string(),
                    name: "Demo MCP".to_string(),
                    version: "1.0.0".to_string(),
                    description: "Demo plugin".to_string(),
                    command: "node".to_string(),
                    args: vec!["index.mjs".to_string()],
                    entry_path: "/tmp/index.mjs".to_string(),
                    env_allowlist: vec!["PATH".to_string()],
                    manifest_hash: "sha256:aaa".to_string(),
                    entry_hash: "sha256:bbb".to_string(),
                },
                status: kernel::PluginStatus::ToolsPending,
                tools: vec![kernel::PluginToolInfo {
                    plugin_id: "demo-mcp".to_string(),
                    name: "echo".to_string(),
                    description: "Echo input".to_string(),
                    input_schema: serde_json::json!({"type": "object"}),
                    auto_approve: false,
                }],
                last_error: None,
                updated_at: String::new(),
            })
            .expect("upsert plugin");
        assert_eq!(plugin.tools.len(), 1);
        let toggled = reopened
            .set_plugin_tool_auto_approve("demo-mcp", "echo", true)
            .expect("toggle auto_approve");
        assert!(toggled.tools[0].auto_approve);

        let u_rule = reopened
            .save_user_guard_rule(&kernel::UserGuardRule {
                id: String::new(),
                name: "Block prod drop".to_string(),
                target: "ssh".to_string(),
                pattern: "DROP DATABASE".to_string(),
                action: kernel::UserRuleAction::Deny,
                enabled: true,
                updated_at: String::new(),
            })
            .expect("save user guard rule");
        assert_eq!(u_rule.action, kernel::UserRuleAction::Deny);
        let ex = reopened
            .save_guard_rule_exception(&kernel::GuardRuleException {
                id: String::new(),
                rule_id: "default.external_submit".to_string(),
                scope: "https://internal.example".to_string(),
                note: "Trusted staging form".to_string(),
                created_at: String::new(),
            })
            .expect("save rule exception");
        assert_eq!(ex.rule_id, "default.external_submit");
        assert_eq!(
            reopened.list_user_guard_rules().expect("list rules").len(),
            1
        );
        assert_eq!(
            reopened
                .list_guard_rule_exceptions()
                .expect("list ex")
                .len(),
            1
        );
        reopened
            .reset_user_guard_rules_and_exceptions()
            .expect("reset rules");
        assert!(reopened
            .list_user_guard_rules()
            .expect("empty rules")
            .is_empty());

        let role = reopened
            .save_custom_role(&kernel::CustomRoleConfig {
                id: "my-auditor".to_string(),
                name: "My Auditor".to_string(),
                description: "Read-only auditor".to_string(),
                system_prompt: "Audit carefully.".to_string(),
                allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string()],
                max_tool_steps: 5,
                max_duration_secs: 60,
                updated_at: String::new(),
            })
            .expect("save custom role");
        assert_eq!(role.id, "my-auditor");
        assert_eq!(reopened.list_custom_roles().expect("list roles").len(), 1);

        // v008 Goal Phase 1-3 tables & columns CRUD smoke test
        let conv = reopened
            .create_conversation(Some("Tagged Conv".to_string()), None, None)
            .expect("create conv");
        let tagged = reopened
            .update_conversation_tags(&conv.id, &["Research".to_string(), "p0".to_string()])
            .expect("tag conv");
        assert_eq!(tagged.tags, vec!["research".to_string(), "p0".to_string()]);

        let fb = reopened
            .save_feedback(&crate::FeedbackReport {
                id: String::new(),
                title: "Gateway timeout".to_string(),
                description: "Hit timeout on stream".to_string(),
                error_code: Some("NET-010".to_string()),
                source_file: Some("crates/net/src/sse.rs".to_string()),
                source_line: Some(88),
                module_path: Some("net::sse".to_string()),
                run_id: Some("run-1".to_string()),
                conversation_id: Some(conv.id.clone()),
                tags: vec!["network".to_string()],
                status: kernel::FeedbackStatus::Open,
                platform: "macos".to_string(),
                app_version: "0.1.0".to_string(),
                diagnostics_json: "{}".to_string(),
                created_at: String::new(),
                updated_at: String::new(),
            })
            .expect("save feedback");
        assert_eq!(fb.status, kernel::FeedbackStatus::Open);
        reopened
            .record_telemetry_metric(
                "run_failed",
                Some("NET-010"),
                Some("crates/net/src/sse.rs"),
                Some(88),
                Some("net::sse"),
                1250,
                420,
            )
            .expect("record metric");
        let dash = reopened.query_monitor_dashboard(24).expect("query monitor");
        assert_eq!(dash.total_runs, 1);
        assert_eq!(dash.failed_runs, 1);
        assert_eq!(dash.open_feedback, 1);
        assert_eq!(dash.hotspots.len(), 1);
        assert_eq!(dash.hotspots[0].source_line, Some(88));

        let job = reopened
            .save_schedule_job(&kernel::ScheduleJob {
                id: String::new(),
                name: "Daily Research".to_string(),
                prompt: "Summarize updates".to_string(),
                skill_id: Some("browser-research".to_string()),
                role_id: Some("research_scientist".to_string()),
                conversation_id: None,
                model: None,
                timeout_secs: None,
                trigger: kernel::ScheduleTrigger::Interval { secs: 300 },
                enabled: true,
                tags: vec!["daily".to_string()],
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save schedule job");
        assert_eq!(reopened.list_schedule_jobs().expect("list jobs").len(), 1);
        reopened
            .save_schedule_run(&crate::ScheduleRunRecord {
                id: String::new(),
                job_id: job.id.clone(),
                run_id: Some("run-s1".to_string()),
                status: "completed".to_string(),
                summary: "ok".to_string(),
                error_code: None,
                started_at: String::new(),
                finished_at: None,
                duration_ms: 210,
            })
            .expect("save schedule run");
        assert_eq!(
            reopened
                .list_schedule_runs(Some(&job.id), 10)
                .expect("list runs")
                .len(),
            1
        );

        let todo = reopened
            .save_todo(&kernel::TodoItem {
                id: String::new(),
                title: "Verify v008".to_string(),
                done: false,
                priority: kernel::TodoPriority::High,
                tags: vec!["phase1a".to_string()],
                due_at: None,
                linked_task_id: None,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .expect("save todo");
        assert_eq!(
            reopened
                .list_todos(true, Some("phase1a"))
                .expect("list todos")
                .len(),
            1
        );
        assert!(reopened.delete_todo(&todo.id).expect("delete todo"));

        let task = reopened
            .save_work_task(&kernel::WorkTaskItem {
                id: String::new(),
                parent_id: None,
                title: "Ship Phase 1A".to_string(),
                description: "Contracts + v008".to_string(),
                status: kernel::WorkTaskStatus::InProgress,
                assigned_role: Some("software_engineer".to_string()),
                tags: vec!["goal".to_string()],
                acceptance_criteria: vec!["tests green".to_string()],
                evidence_refs: vec!["ref-1".to_string()],
                linked_run_id: None,
                progress_pct: 50,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .expect("save work task");
        assert_eq!(
            reopened
                .list_work_tasks(None, Some("software_engineer"), None)
                .expect("list tasks")
                .len(),
            1
        );
        assert!(reopened.delete_work_task(&task.id).expect("delete task"));

        // Verify v009/v016 Round 3 & Card 6 tables & GlobalConfig / Conversation extensions
        let mut cfg = reopened.get_config().expect("get v009 config");
        cfg.default_permission_mode = kernel::PermissionMode::Collaborate;
        cfg.command_allow_prefixes = vec!["cargo test:*".to_string()];
        cfg.command_deny_prefixes = vec!["git push --force:*".to_string()];
        cfg.strict_grounding = true;
        let saved_cfg = reopened.save_config(&cfg).expect("save v009 config");
        assert_eq!(
            saved_cfg.default_permission_mode,
            kernel::PermissionMode::Collaborate
        );
        assert_eq!(
            saved_cfg.command_allow_prefixes,
            vec!["cargo test:*".to_string()]
        );
        assert_eq!(
            saved_cfg.command_deny_prefixes,
            vec!["git push --force:*".to_string()]
        );
        assert!(saved_cfg.strict_grounding);

        reopened
            .update_conversation_workspace(&conv.id, Some("/tmp/demo-repo"), None, None)
            .expect("bind workspace root");
        let bound = reopened
            .update_conversation_workspace(
                &conv.id,
                Some("/tmp/demo-repo"),
                Some("/tmp/demo-repo/.worktrees/feat-a"),
                Some("feat-a"),
            )
            .expect("bind workspace");
        assert_eq!(bound.workspace_root.as_deref(), Some("/tmp/demo-repo"));
        assert_eq!(bound.worktree_branch.as_deref(), Some("feat-a"));

        let perm_conv = reopened
            .update_conversation_permission(&conv.id, kernel::PermissionMode::Plan)
            .expect("set permission");
        assert_eq!(perm_conv.permission_mode, kernel::PermissionMode::Plan);

        let cp = reopened
            .save_git_checkpoint(&kernel::GitCheckpoint {
                id: String::new(),
                conversation_id: conv.id.clone(),
                label: "Before execute".to_string(),
                snapshot_ref: "stash@{0}".to_string(),
                files_changed: 3,
                created_at: String::new(),
            })
            .expect("save checkpoint");
        assert_eq!(
            reopened
                .list_git_checkpoints(&conv.id)
                .expect("list cp")
                .len(),
            1
        );
        assert_eq!(cp.files_changed, 3);

        let wf = reopened
            .save_workflow_state(&kernel::WorkflowState {
                conversation_id: conv.id.clone(),
                stage: kernel::WorkflowStage::AwaitingApproval,
                summary: "Refactor parser".to_string(),
                steps: vec![kernel::WorkflowPlanStep {
                    id: "s1".to_string(),
                    title: "Update lexer".to_string(),
                    done: false,
                    verify_cmd: Some("cargo test".to_string()),
                    ..Default::default()
                }],
                read_files: vec!["src/lib.rs".to_string()],
                ..Default::default()
            })
            .expect("save workflow");
        assert_eq!(wf.stage, kernel::WorkflowStage::AwaitingApproval);
        assert_eq!(
            reopened
                .get_workflow_state(&conv.id)
                .expect("get workflow")
                .expect("workflow exists")
                .steps
                .len(),
            1
        );

        reopened
            .save_terminal_history(
                Some(&conv.id),
                &kernel::TerminalExecResult {
                    exec_id: "term-v9-1".to_string(),
                    cwd: "/tmp/demo-repo".to_string(),
                    command: "cargo test".to_string(),
                    exit_code: 0,
                    stdout: "ok".to_string(),
                    stderr: String::new(),
                    stored_output_id: None,
                    duration_ms: 145,
                },
            )
            .expect("save terminal history");
        assert_eq!(
            reopened
                .list_terminal_history(Some(&conv.id), 10)
                .expect("list terminal history")
                .len(),
            1
        );

        // v011: legacy `ssh_profiles` table must be dropped after migration.
        let verify_conn = Connection::open(&db_path).expect("reopen raw db for v011 check");
        let ssh_profiles_count: i64 = verify_conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'ssh_profiles'",
                [],
                |row| row.get(0),
            )
            .expect("query sqlite_master");
        assert_eq!(
            ssh_profiles_count, 0,
            "v011 must drop legacy ssh_profiles table"
        );

        // v013: `hook_approvals` table exists and persists workspace hook SHA-256 approvals.
        assert_eq!(
            reopened
                .get_hook_approval("/tmp/demo-repo")
                .expect("get empty hook approval"),
            None
        );
        reopened
            .save_hook_approval("/tmp/demo-repo", "abc123")
            .expect("save hook approval");
        assert_eq!(
            reopened
                .get_hook_approval("/tmp/demo-repo")
                .expect("get saved hook approval"),
            Some("abc123".to_string())
        );

        // v014: verify auxiliary/commit model routing, commit_style, and reasoning_effort CRUD.
        let mut cfg14 = reopened.get_config().expect("get v014 config");
        cfg14.auxiliary_model = Some(kernel::DEFAULT_MODEL_ID.into());
        cfg14.commit_model = Some(kernel::DEFAULT_MODEL_ID.into());
        cfg14.default_reasoning_effort = kernel::ReasoningEffort::High;
        cfg14.commit_style = "conventional_commits".to_string();
        let saved14 = reopened.save_config(&cfg14).expect("save v014 config");
        assert_eq!(
            saved14.auxiliary_model.as_deref(),
            Some(kernel::DEFAULT_MODEL_ID)
        );
        assert_eq!(
            saved14.commit_model.as_deref(),
            Some(kernel::DEFAULT_MODEL_ID)
        );
        assert_eq!(
            saved14.default_reasoning_effort,
            kernel::ReasoningEffort::High
        );
        assert_eq!(saved14.commit_style, "conventional_commits");

        let inherited = reopened
            .create_conversation(Some("Inherited Effort".to_string()), None, None)
            .expect("create conv inheriting effort");
        assert_eq!(inherited.reasoning_effort, kernel::ReasoningEffort::High);
        let updated_effort = reopened
            .update_conversation_reasoning_effort(&inherited.id, kernel::ReasoningEffort::Low)
            .expect("update conv effort");
        assert_eq!(
            updated_effort.reasoning_effort,
            kernel::ReasoningEffort::Low
        );

        // v015: verify persistent browser_space_id roundtrips cleanly on an upgraded database.
        let with_space = reopened
            .update_conversation_browser_state(
                &inherited.id,
                None,
                Some(kernel::BrowserControlState::Agent),
                Some(Some("space-v15")),
            )
            .expect("save v015 browser_space_id");
        assert_eq!(with_space.browser_space_id.as_deref(), Some("space-v15"));
        let reloaded = reopened
            .get_conversation(&inherited.id)
            .expect("reload v015 conversation");
        assert_eq!(reloaded.browser_space_id.as_deref(), Some("space-v15"));
        let cleared = reopened
            .update_conversation_browser_state(
                &inherited.id,
                None,
                Some(kernel::BrowserControlState::Idle),
                Some(None),
            )
            .expect("clear v015 browser_space_id");
        assert_eq!(cleared.browser_space_id, None);

        // v016: verify prompt fanout sessions/branches roundtrip and R5 crash recovery.
        let seeded_fanout = reopened
            .save_fanout_session(&kernel::FanoutSessionView {
                session_id: "fanout-v16-1".to_string(),
                conversation_id: inherited.id.clone(),
                workspace_root: "/tmp/demo-repo".to_string(),
                prompt: "Compare implementations".to_string(),
                base_checkpoint_id: "cp-base-1".to_string(),
                base_sha: "deadbeef".to_string(),
                status: "running".to_string(),
                merged_branch_id: None,
                pre_merge_checkpoint_id: None,
                merge_outcome: None,
                branches: vec![
                    kernel::FanoutBranchSummary {
                        branch_id: "br-v16-0".to_string(),
                        model_id: "model-a".to_string(),
                        branch_name: "noexp/fanout/fanout-v16-1/0-model-a".to_string(),
                        worktree_path: "/tmp/wt/fanout-v16-1-0".to_string(),
                        status: "running".to_string(),
                        reply: String::new(),
                        error: None,
                        verification_status: "running".to_string(),
                        diff: String::new(),
                        changed_files: Vec::new(),
                        prompt_tokens: Some(120),
                        completion_tokens: Some(45),
                        total_tokens: None,
                        duration_ms: 820,
                    },
                    kernel::FanoutBranchSummary {
                        branch_id: "br-v16-1".to_string(),
                        model_id: "model-b".to_string(),
                        branch_name: "noexp/fanout/fanout-v16-1/1-model-b".to_string(),
                        worktree_path: "/tmp/wt/fanout-v16-1-1".to_string(),
                        status: "completed".to_string(),
                        reply: "Done B".to_string(),
                        error: None,
                        verification_status: "passed".to_string(),
                        diff: "diff --git a/a.txt b/a.txt\n".to_string(),
                        changed_files: vec!["a.txt".to_string()],
                        prompt_tokens: None,
                        completion_tokens: None,
                        total_tokens: None,
                        duration_ms: 640,
                    },
                ],
                created_at: String::new(),
                updated_at: String::new(),
            })
            .expect("save v016 fanout session");
        assert_eq!(seeded_fanout.branches.len(), 2);
        let fetched_by_conv = reopened
            .get_fanout_session(None, Some(&inherited.id))
            .expect("get latest fanout by conv")
            .expect("fanout exists");
        assert_eq!(fetched_by_conv.session_id, "fanout-v16-1");
        assert_eq!(fetched_by_conv.branches[1].changed_files, vec!["a.txt"]);
        // v029: a reported count and "not reported" both survive the round trip.
        let usage = |b: &kernel::FanoutBranchSummary| {
            (b.prompt_tokens, b.completion_tokens, b.total_tokens)
        };
        assert_eq!(
            usage(&fetched_by_conv.branches[0]),
            (Some(120), Some(45), None)
        );
        assert_eq!(usage(&fetched_by_conv.branches[1]), (None, None, None));

        let recovered_fanouts = reopened
            .recover_interrupted_fanouts()
            .expect("recover interrupted fanouts");
        assert_eq!(recovered_fanouts.len(), 1);
        assert_eq!(recovered_fanouts[0].status, "interrupted");
        assert_eq!(recovered_fanouts[0].branches[0].status, "interrupted");
        assert_eq!(recovered_fanouts[0].branches[1].status, "completed");
        assert!(
            reopened
                .recover_interrupted_fanouts()
                .expect("idempotent recovery")
                .is_empty(),
            "second fanout recovery must find zero remaining in-progress sessions"
        );

        // v017: verify message_queue CRUD + pause state roundtrips on an upgraded database.
        let queued = reopened
            .enqueue_message(&inherited.id, "v017 queued prompt", &[])
            .expect("enqueue v017 message");
        assert_eq!(queued.status, kernel::QueuedMessageStatus::Pending);
        let q_snap = reopened
            .list_message_queue(&inherited.id)
            .expect("list v017 queue");
        assert!(!q_snap.paused);
        assert_eq!(q_snap.items.len(), 1);
        assert_eq!(q_snap.items[0].id, queued.id);

        // v018: verify conversation file-edit grants & workspace skill SHA-256 approvals roundtrip.
        assert!(!reopened
            .has_conversation_file_edit_grant(&inherited.id)
            .expect("check empty file edit grant"));
        reopened
            .grant_conversation_file_edit(&inherited.id)
            .expect("grant file edit");
        assert!(reopened
            .has_conversation_file_edit_grant(&inherited.id)
            .expect("check granted file edit"));
        reopened
            .save_skill_approval("/tmp/demo-repo", "custom-skill", "sha256-v18-ok")
            .expect("save skill approval");
        assert_eq!(
            reopened
                .get_skill_approval("/tmp/demo-repo", "custom-skill")
                .expect("get skill approval"),
            Some("sha256-v18-ok".to_string())
        );
    }
}
