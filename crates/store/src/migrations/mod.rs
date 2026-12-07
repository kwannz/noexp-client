//! 职责：管理单基线 SQLite Schema DDL 初始化、确定性 `SchemaFingerprint` 校验与不兼容旧库的无损 `.bak.<ts>` 归档重建。
//! 边界与依赖：位于 `crates/store/src/migrations`，仅依赖 `rusqlite`、`chrono`、`crate::repo` 与 `kernel::sha256_hex`。
//! 核心不变量/约束：指纹仅由排序后的表、列、外键、索引及视图/触发器 DDL 决定（忽略 `sqlite_%`）；幂等重开零写操作；归档绝不越出 `db_path.parent()`。

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::Utc;
use kernel::{sha256_hex, AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};

use crate::repo::{query_vec, RowExt};
use crate::DbResultExt;

const HISTORY_DDL: &str = "CREATE TABLE undo_intents (intent_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, target_pi_entry_id TEXT, target_git_ref TEXT NOT NULL, stage TEXT NOT NULL CHECK (stage IN ('pending','git_done','committed')), record_json TEXT NOT NULL, redo_available INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE UNIQUE INDEX idx_undo_pending ON undo_intents(conversation_id) WHERE stage <> 'committed';
CREATE INDEX idx_undo_conversation ON undo_intents(conversation_id);
CREATE TABLE pi_turn_checkpoints (conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, user_message_id TEXT NOT NULL, checkpoint_id TEXT NOT NULL, PRIMARY KEY (conversation_id, user_message_id));
CREATE TABLE pi_history_heads (conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, message_id TEXT, entry_id TEXT);
";

const PROVIDERS_DDL: &str = "
CREATE TABLE model_providers (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, base_url TEXT NOT NULL, api_kind TEXT NOT NULL DEFAULT 'openai_completions' CHECK (api_kind IN ('openai_completions','openai_responses')), enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)), has_api_key INTEGER NOT NULL DEFAULT 0 CHECK (has_api_key IN (0,1)), updated_at TEXT NOT NULL);
CREATE TABLE provider_catalog_cache (provider_id TEXT NOT NULL REFERENCES model_providers(id) ON DELETE CASCADE, model_id TEXT NOT NULL, spec_json TEXT NOT NULL, synced_at TEXT NOT NULL, PRIMARY KEY (provider_id, model_id));
CREATE INDEX idx_provider_catalog_cache_provider ON provider_catalog_cache(provider_id, synced_at DESC);
";

pub const BASELINE_SCHEMA_VERSION: u32 = 1;

const BASELINE_DDL: &str = "
CREATE TABLE schema_baseline (id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL, fingerprint TEXT NOT NULL, initialized_at TEXT NOT NULL);
CREATE TABLE ssh_hosts (id TEXT PRIMARY KEY, alias TEXT NOT NULL, label TEXT NOT NULL, read_only_mode INTEGER NOT NULL DEFAULT 1, updated_at TEXT NOT NULL, remote_dir TEXT);
CREATE TABLE conversations (id TEXT PRIMARY KEY, title TEXT NOT NULL, active_model TEXT NOT NULL, preset_id TEXT, root_message_id TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, browser_profile_id TEXT, browser_control_state TEXT NOT NULL DEFAULT 'idle', tags_json TEXT NOT NULL DEFAULT '[]', permission_mode TEXT NOT NULL DEFAULT 'supervised', workspace_root TEXT, worktree_path TEXT, worktree_branch TEXT, reasoning_effort TEXT NOT NULL DEFAULT 'default', browser_space_id TEXT, workspace_creation_pending INTEGER NOT NULL DEFAULT 0 CHECK (workspace_creation_pending IN (0, 1)), parent_conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL, fork_message_id TEXT, context_end_message_id TEXT, workspace_owner_id TEXT REFERENCES conversations(id) ON DELETE RESTRICT, workspace_creation_token BLOB CHECK (workspace_creation_token IS NULL OR (typeof(workspace_creation_token) = 'blob' AND length(workspace_creation_token) = 16)), ssh_profile_id TEXT REFERENCES ssh_hosts(id) ON DELETE SET NULL, context_epoch INTEGER NOT NULL DEFAULT 0, pi_session_file TEXT, pi_session_id TEXT);
CREATE INDEX conversations_parent ON conversations(parent_conversation_id);
CREATE INDEX conversations_workspace_owner ON conversations(workspace_owner_id);
CREATE INDEX idx_conversations_updated_created ON conversations(updated_at DESC, created_at DESC);
CREATE TABLE message_nodes (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, parent_id TEXT, children_ids_json TEXT NOT NULL DEFAULT '[]', active_child_id TEXT, role TEXT NOT NULL, model TEXT, content TEXT NOT NULL, reasoning TEXT, reasoning_duration_ms INTEGER, muted_from_context INTEGER NOT NULL DEFAULT 0, attachments_json TEXT NOT NULL DEFAULT '[]', token_usage_json TEXT, created_at TEXT NOT NULL, token_count INTEGER NOT NULL DEFAULT 0, bot_id TEXT, FOREIGN KEY(conversation_id) REFERENCES conversations(id) ON DELETE CASCADE);
CREATE INDEX idx_message_nodes_conversation_id ON message_nodes(conversation_id);
CREATE TABLE global_config (id INTEGER PRIMARY KEY CHECK (id = 1), gateway_base_url TEXT NOT NULL, api_key TEXT NOT NULL, global_user_rules TEXT NOT NULL, default_model TEXT NOT NULL, max_self_heal_retries INTEGER NOT NULL, default_permission_mode TEXT NOT NULL DEFAULT 'supervised', command_allow_prefixes_json TEXT NOT NULL DEFAULT '[]', command_deny_prefixes_json TEXT NOT NULL DEFAULT '[]', strict_grounding INTEGER NOT NULL DEFAULT 0, auxiliary_model TEXT, commit_model TEXT, default_reasoning_effort TEXT NOT NULL DEFAULT 'default', commit_style TEXT NOT NULL DEFAULT 'repo_conventions', gateway_transport TEXT NOT NULL DEFAULT 'websocket' CHECK (gateway_transport IN ('websocket','http')), gateway_migration_notice INTEGER NOT NULL DEFAULT 0, gateway_key_needs_replacement INTEGER NOT NULL DEFAULT 0, compaction_settings_json TEXT NOT NULL DEFAULT '{}');
CREATE TABLE scenario_presets (id TEXT PRIMARY KEY, title TEXT NOT NULL, subtitle TEXT NOT NULL, icon TEXT NOT NULL, system_prompt TEXT NOT NULL, enabled_tools_json TEXT NOT NULL, default_model TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0, builtin_version INTEGER NOT NULL DEFAULT 0, is_custom INTEGER NOT NULL DEFAULT 0, category TEXT NOT NULL DEFAULT 'general', tags_json TEXT NOT NULL DEFAULT '[]', version TEXT NOT NULL DEFAULT '1.0.0', recommended_role TEXT, allowed_tools_json TEXT NOT NULL DEFAULT '[]', checklist_json TEXT NOT NULL DEFAULT '[]', usage_count INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL DEFAULT '');
CREATE TABLE offloaded_refs (ref_id TEXT PRIMARY KEY, source TEXT NOT NULL, preview TEXT NOT NULL, content TEXT NOT NULL, total_chars INTEGER NOT NULL, created_at TEXT NOT NULL, conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE);
CREATE INDEX idx_offloaded_refs_conversation_id ON offloaded_refs(conversation_id);
CREATE TABLE run_trace (id INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, parent_run_id TEXT, conversation_id TEXT NOT NULL, seq INTEGER NOT NULL, ts TEXT NOT NULL, phase TEXT NOT NULL, turn INTEGER NOT NULL DEFAULT 0, attempt INTEGER NOT NULL DEFAULT 0, step INTEGER NOT NULL DEFAULT 0, role TEXT, event TEXT NOT NULL, error_code TEXT, summary TEXT NOT NULL);
CREATE UNIQUE INDEX idx_run_trace_run_id ON run_trace(run_id, seq);
CREATE INDEX idx_run_trace_parent_run_id ON run_trace(parent_run_id);
CREATE INDEX idx_run_trace_conversation_id ON run_trace(conversation_id, id DESC);
CREATE INDEX idx_run_trace_ts ON run_trace(ts);
CREATE TABLE compaction_segments (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, level TEXT NOT NULL CHECK (level = 'summary'), start_message_id TEXT NOT NULL, end_message_id TEXT NOT NULL, message_count INTEGER NOT NULL DEFAULT 0, original_tokens INTEGER NOT NULL DEFAULT 0, compacted_tokens INTEGER NOT NULL DEFAULT 0, saved_tokens INTEGER NOT NULL DEFAULT 0, summary_text TEXT NOT NULL, restored INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE INDEX idx_compaction_segments_conv ON compaction_segments(conversation_id, created_at);
CREATE TABLE palaces (id TEXT PRIMARY KEY, name TEXT NOT NULL, backend TEXT NOT NULL DEFAULT 'embedded_sqlite', external_url TEXT, embedding_model TEXT NOT NULL DEFAULT 'text-embedding-3-small', embedding_dim INTEGER NOT NULL DEFAULT 1536, chunk_size INTEGER NOT NULL DEFAULT 800, chunk_overlap INTEGER NOT NULL DEFAULT 120, keyword_only INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL);
CREATE TABLE conversation_palace_mounts (conversation_id TEXT NOT NULL, palace_id TEXT NOT NULL, mounted_at TEXT NOT NULL, PRIMARY KEY (conversation_id, palace_id), FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE, FOREIGN KEY (palace_id) REFERENCES palaces(id) ON DELETE CASCADE);
CREATE TABLE conversation_site_permissions (conversation_id TEXT NOT NULL, origin TEXT NOT NULL, granted_at TEXT NOT NULL, PRIMARY KEY (conversation_id, origin), FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE);
CREATE TABLE conversation_capabilities (conversation_id TEXT NOT NULL, capability TEXT NOT NULL, granted_at TEXT NOT NULL, PRIMARY KEY (conversation_id, capability), FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE);
CREATE TABLE plugins (id TEXT PRIMARY KEY, name TEXT NOT NULL, version TEXT NOT NULL, description TEXT NOT NULL, command TEXT NOT NULL, args_json TEXT NOT NULL DEFAULT '[]', entry_path TEXT NOT NULL, env_allowlist_json TEXT NOT NULL DEFAULT '[]', manifest_hash TEXT NOT NULL DEFAULT '', entry_hash TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'manifest_pending', last_error TEXT, updated_at TEXT NOT NULL);
CREATE TABLE plugin_tools (plugin_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, input_schema_json TEXT NOT NULL DEFAULT '{}', auto_approve INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (plugin_id, name), FOREIGN KEY (plugin_id) REFERENCES plugins(id) ON DELETE CASCADE);
CREATE TABLE user_guard_rules (id TEXT PRIMARY KEY, name TEXT NOT NULL, target TEXT NOT NULL, pattern TEXT NOT NULL, action TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, updated_at TEXT NOT NULL);
CREATE TABLE guard_rule_exceptions (id TEXT PRIMARY KEY, rule_id TEXT NOT NULL, scope TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL);
CREATE INDEX idx_guard_rule_exceptions_rule ON guard_rule_exceptions (rule_id);
CREATE TABLE custom_agent_roles (id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL, system_prompt TEXT NOT NULL, allowed_tools_json TEXT NOT NULL DEFAULT '[]', max_tool_steps INTEGER NOT NULL DEFAULT 8, max_duration_secs INTEGER NOT NULL DEFAULT 120, updated_at TEXT NOT NULL);
CREATE TABLE feedback_reports (id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT NOT NULL, error_code TEXT, source_file TEXT, source_line INTEGER, module_path TEXT, run_id TEXT, conversation_id TEXT, tags_json TEXT NOT NULL DEFAULT '[]', status TEXT NOT NULL DEFAULT 'open', platform TEXT NOT NULL DEFAULT '', app_version TEXT NOT NULL DEFAULT '', diagnostics_json TEXT NOT NULL DEFAULT '{}', created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX idx_feedback_status_created ON feedback_reports (status, created_at DESC);
CREATE TABLE telemetry_events (id INTEGER PRIMARY KEY AUTOINCREMENT, event TEXT NOT NULL, error_code TEXT, source_file TEXT, source_line INTEGER, module_path TEXT, duration_ms INTEGER NOT NULL DEFAULT 0, tokens INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE INDEX idx_telemetry_created ON telemetry_events (created_at DESC);
CREATE INDEX idx_telemetry_error_code ON telemetry_events (error_code, source_file, source_line);
CREATE TABLE schedule_jobs (id TEXT PRIMARY KEY, name TEXT NOT NULL, prompt TEXT NOT NULL, skill_id TEXT, role_id TEXT, conversation_id TEXT, model TEXT, trigger_json TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, tags_json TEXT NOT NULL DEFAULT '[]', next_run_at TEXT, last_run_at TEXT, last_status TEXT, run_count INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, timeout_secs INTEGER);
CREATE TABLE schedule_runs (id TEXT PRIMARY KEY, job_id TEXT NOT NULL, run_id TEXT, status TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '', error_code TEXT, started_at TEXT NOT NULL, finished_at TEXT, duration_ms INTEGER NOT NULL DEFAULT 0, FOREIGN KEY(job_id) REFERENCES schedule_jobs(id) ON DELETE CASCADE);
CREATE INDEX idx_schedule_runs_job_started ON schedule_runs (job_id, started_at DESC);
CREATE TABLE todo_items (id TEXT PRIMARY KEY, title TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, priority TEXT NOT NULL DEFAULT 'medium', tags_json TEXT NOT NULL DEFAULT '[]', due_at TEXT, linked_task_id TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE work_tasks (id TEXT PRIMARY KEY, parent_id TEXT, title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'todo', assigned_role TEXT, tags_json TEXT NOT NULL DEFAULT '[]', acceptance_criteria_json TEXT NOT NULL DEFAULT '[]', evidence_refs_json TEXT NOT NULL DEFAULT '[]', linked_run_id TEXT, progress_pct INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX idx_work_tasks_parent ON work_tasks (parent_id, updated_at DESC);
CREATE TABLE version_milestones (version TEXT PRIMARY KEY, tag TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL, released_at TEXT NOT NULL, changes_json TEXT NOT NULL DEFAULT '[]');
CREATE TABLE git_checkpoints (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, label TEXT NOT NULL, snapshot_ref TEXT NOT NULL, files_changed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE INDEX idx_git_checkpoints_conv ON git_checkpoints (conversation_id, created_at DESC);
CREATE TABLE workflow_states (conversation_id TEXT PRIMARY KEY, stage TEXT NOT NULL DEFAULT 'plan', summary TEXT NOT NULL DEFAULT '', steps_json TEXT NOT NULL DEFAULT '[]', grounding_warnings_json TEXT NOT NULL DEFAULT '[]', read_files_json TEXT NOT NULL DEFAULT '[]', verified_commands_json TEXT NOT NULL DEFAULT '[]', updated_at TEXT NOT NULL, verification_json TEXT NOT NULL DEFAULT '[]', open_questions_json TEXT NOT NULL DEFAULT '[]');
CREATE TABLE terminal_history (exec_id TEXT PRIMARY KEY, conversation_id TEXT, cwd TEXT NOT NULL, command TEXT NOT NULL, exit_code INTEGER NOT NULL, stdout TEXT NOT NULL DEFAULT '', stderr TEXT NOT NULL DEFAULT '', offloaded_ref_id TEXT, duration_ms INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE INDEX idx_terminal_history_conv ON terminal_history (conversation_id, created_at DESC);
CREATE TABLE runs (run_id TEXT PRIMARY KEY, parent_run_id TEXT, conversation_id TEXT NOT NULL, assistant_message_id TEXT NOT NULL, model_id TEXT NOT NULL, phase TEXT NOT NULL, last_tool_name TEXT, last_tool_status TEXT, started_at TEXT NOT NULL, updated_at TEXT NOT NULL, ended_at TEXT);
CREATE INDEX idx_runs_phase ON runs(phase);
CREATE INDEX idx_runs_conv_phase ON runs(conversation_id, phase);
CREATE TABLE hook_approvals (workspace_root TEXT PRIMARY KEY, config_sha256 TEXT NOT NULL, approved_at TEXT NOT NULL);
CREATE TABLE fanout_sessions (session_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, workspace_root TEXT NOT NULL, prompt TEXT NOT NULL, base_checkpoint_id TEXT NOT NULL, base_sha TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'running', merged_branch_id TEXT, pre_merge_checkpoint_id TEXT, merge_outcome_json TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX idx_fanout_sessions_conv ON fanout_sessions (conversation_id, updated_at DESC);
CREATE INDEX idx_fanout_sessions_status ON fanout_sessions (status);
CREATE TABLE fanout_branches (branch_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0, model_id TEXT NOT NULL, branch_name TEXT NOT NULL, worktree_path TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending', reply TEXT NOT NULL DEFAULT '', error TEXT, verification_status TEXT NOT NULL DEFAULT 'pending', diff TEXT NOT NULL DEFAULT '', changed_files_json TEXT NOT NULL DEFAULT '[]', prompt_tokens INTEGER NOT NULL DEFAULT 0, completion_tokens INTEGER NOT NULL DEFAULT 0, duration_ms INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, reported_usage_json TEXT, FOREIGN KEY (session_id) REFERENCES fanout_sessions(session_id) ON DELETE CASCADE);
CREATE INDEX idx_fanout_branches_session ON fanout_branches (session_id, position ASC);
CREATE TABLE queued_messages (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, content TEXT NOT NULL, attachments_json TEXT NOT NULL DEFAULT '[]', status TEXT NOT NULL DEFAULT 'pending', dispatched_run_id TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX idx_queued_messages_conv_status_created ON queued_messages(conversation_id, status, created_at);
CREATE INDEX idx_queued_messages_dispatched_run ON queued_messages(dispatched_run_id);
CREATE TABLE conversation_queue_state (conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, paused INTEGER NOT NULL DEFAULT 0, pause_reason TEXT, updated_at TEXT NOT NULL);
CREATE TABLE conversation_file_edit_grants (conversation_id TEXT PRIMARY KEY, granted_at TEXT NOT NULL);
CREATE TABLE recent_workspaces (visit_id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
CREATE TABLE abandoned_workspace_receipts (token BLOB PRIMARY KEY NOT NULL CHECK (typeof(token) = 'blob' AND length(token) = 16), path TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE conversation_drafts (conversation_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, text TEXT NOT NULL, revision INTEGER NOT NULL CHECK (revision BETWEEN 1 AND 4294967295));
CREATE TABLE model_directory (model_id TEXT PRIMARY KEY NOT NULL, synced_at TEXT NOT NULL, spec_json TEXT);
CREATE TABLE conversation_bots (conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, id TEXT NOT NULL, name TEXT NOT NULL, model_id TEXT NOT NULL, role TEXT, reasoning_effort TEXT NOT NULL, position INTEGER NOT NULL, palace_id TEXT, PRIMARY KEY (conversation_id, id));
CREATE TABLE request_usage (id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id TEXT NOT NULL, run_id TEXT NOT NULL, message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE, input_tokens INTEGER, cached_tokens INTEGER, output_tokens INTEGER, reasoning_tokens INTEGER, total_tokens INTEGER, context_epoch INTEGER NOT NULL, created_at TEXT NOT NULL, prompt_cache_key TEXT NOT NULL DEFAULT 'not_sent' CHECK (prompt_cache_key IN ('not_sent', 'sent', 'rejected')));
CREATE INDEX idx_request_usage_message ON request_usage(message_id, id);
CREATE INDEX idx_request_usage_conversation ON request_usage(conversation_id);
CREATE TABLE run_items (id INTEGER PRIMARY KEY AUTOINCREMENT, message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE, run_id TEXT NOT NULL, turn INTEGER NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('function_call', 'function_call_output')), call_id TEXT NOT NULL, name TEXT, body TEXT NOT NULL, tokens INTEGER NOT NULL, created_at TEXT NOT NULL);
CREATE INDEX idx_run_items_message ON run_items(message_id, id);
CREATE TABLE schedule_versions (job_id TEXT NOT NULL REFERENCES schedule_jobs(id) ON DELETE CASCADE, revision INTEGER NOT NULL, saved_at TEXT NOT NULL, definition TEXT NOT NULL, PRIMARY KEY (job_id, revision));
CREATE TABLE pi_projection_cursors (session_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, jsonl_path TEXT NOT NULL, indexed_byte_offset INTEGER NOT NULL DEFAULT 0 CHECK (indexed_byte_offset >= 0), last_entry_id TEXT, updated_at TEXT NOT NULL);
CREATE INDEX idx_pi_projection_cursors_conversation ON pi_projection_cursors(conversation_id, updated_at DESC);
CREATE TABLE pi_entries (session_id TEXT NOT NULL, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, entry_id TEXT NOT NULL, parent_entry_id TEXT, message_id TEXT REFERENCES message_nodes(id) ON DELETE SET NULL, compaction_id TEXT, kind TEXT NOT NULL, summary TEXT, created_at TEXT NOT NULL, PRIMARY KEY (session_id, entry_id));
CREATE INDEX idx_pi_entries_conversation ON pi_entries(conversation_id, created_at ASC);
CREATE INDEX idx_pi_entries_message ON pi_entries(message_id);
CREATE VIRTUAL TABLE session_search_fts USING fts5(conversation_id UNINDEXED, content, tokenize = 'trigram');
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaFingerprint(String);

impl SchemaFingerprint {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn canonical() -> &'static SchemaFingerprint {
        static CANONICAL: OnceLock<SchemaFingerprint> = OnceLock::new();
        CANONICAL.get_or_init(|| {
            let conn = Connection::open_in_memory().expect("in-memory SQLite");
            install_baseline_ddl(&conn).expect("baseline DDL");
            Self::compute(&conn).expect("canonical SchemaFingerprint")
        })
    }

    pub fn compute(conn: &Connection) -> AppResult<Self> {
        let mut transcript = String::with_capacity(8192);
        let tables = query_vec(
            conn,
            "SELECT name, COALESCE(sql, '') FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name ASC",
            [],
            |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
        )?;
        for (table, create_sql) in &tables {
            let qt = quote_ident(table);
            transcript.push_str(&format!("TABLE:{table}|{}\n", normalize_sql(create_sql)));
            for line in query_vec(conn, &format!("PRAGMA table_info({qt})"), [], |r| {
                let dflt = r
                    .col::<Option<String>>(4)?
                    .as_deref()
                    .map(normalize_sql)
                    .unwrap_or_else(String::new);
                Ok(format!(
                    "COL:{table}:{}:{}:{}:{}:{dflt}:{}\n",
                    r.col::<i64>(0)?,
                    r.col::<String>(1)?,
                    r.col::<String>(2)?.trim().to_ascii_uppercase(),
                    r.col::<i64>(3)?,
                    r.col::<i64>(5)?,
                ))
            })? {
                transcript.push_str(&line);
            }
            let mut fks = query_vec(conn, &format!("PRAGMA foreign_key_list({qt})"), [], |r| {
                Ok(format!(
                    "FK:{table}:{}->{}({}):{}:{}\n",
                    r.col::<String>(3)?,
                    r.col::<String>(2)?,
                    r.col::<Option<String>>(4)?.as_deref().unwrap_or(""),
                    r.col::<String>(5)?.to_ascii_uppercase(),
                    r.col::<String>(6)?.to_ascii_uppercase(),
                ))
            })?;
            fks.sort();
            for fk in fks {
                transcript.push_str(&fk);
            }
            let indexes = query_vec(
                conn,
                "SELECT name, sql FROM sqlite_master WHERE type = 'index' AND tbl_name = ?1 AND sql IS NOT NULL ORDER BY name ASC",
                [table],
                |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
            )?;
            for (idx_name, idx_sql) in indexes {
                let idx_cols = query_vec(
                    conn,
                    &format!("PRAGMA index_info({})", quote_ident(&idx_name)),
                    [],
                    |r| Ok(r.col::<Option<String>>(2)?.unwrap_or_else(String::new)),
                )?;
                transcript.push_str(&format!(
                    "INDEX:{table}:{idx_name}:{}|{}:{}\n",
                    idx_cols.join(","),
                    idx_cols.len(),
                    normalize_sql(&idx_sql)
                ));
            }
        }
        for (kind, name, tbl, sql) in query_vec(
            conn,
            "SELECT type, name, tbl_name, COALESCE(sql, '') FROM sqlite_master WHERE type IN ('view', 'trigger') AND name NOT LIKE 'sqlite_%' ORDER BY type ASC, name ASC",
            [],
            |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?, r.col::<String>(2)?, r.col::<String>(3)?)),
        )? {
            transcript.push_str(&format!("EXTRA:{kind}:{name}:{tbl}:{}\n", normalize_sql(&sql)));
        }
        Ok(Self(sha256_hex(transcript.as_bytes())))
    }
}

impl fmt::Display for SchemaFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyArchiveNotice {
    pub backup_path: PathBuf,
    pub actual_fingerprint: SchemaFingerprint,
    pub expected_fingerprint: SchemaFingerprint,
    pub legacy_conversation_count: usize,
}

pub(crate) fn is_empty_database(conn: &Connection) -> AppResult<bool> {
    let has: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name NOT LIKE 'sqlite_%')",
            [],
            |r| r.get(0),
        )
        .db()?;
    Ok(!has)
}

fn install_baseline_ddl(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(BASELINE_DDL)?;
    conn.execute_batch(HISTORY_DDL)?;
    conn.execute_batch(PROVIDERS_DDL)
}

pub(crate) fn apply_baseline(conn: &mut Connection) -> AppResult<()> {
    let expected = SchemaFingerprint::canonical();
    let tx = conn.transaction().db()?;
    install_baseline_ddl(&tx).db()?;
    tx.execute(
        "INSERT INTO schema_baseline (id, version, fingerprint, initialized_at) VALUES (1, ?1, ?2, ?3)",
        params![BASELINE_SCHEMA_VERSION, expected.as_str(), Utc::now().to_rfc3339()],
    )
    .db()?;
    tx.commit().db()?;
    let actual = SchemaFingerprint::compute(conn)?;
    if actual != *expected {
        return Err(AppError::Storage(format!(
            "Canonical baseline fingerprint mismatch after initialization: expected {expected}, got {actual}"
        )));
    }
    Ok(())
}

pub(crate) fn ensure_canonical_in_place(conn: &mut Connection) -> AppResult<()> {
    if is_empty_database(conn)? {
        return apply_baseline(conn);
    }
    let (expected, mut actual) = (
        SchemaFingerprint::canonical(),
        SchemaFingerprint::compute(conn)?,
    );
    if actual != *expected && upgrade_known_schema(conn, &actual)? {
        actual = SchemaFingerprint::compute(conn)?;
    }
    if actual != *expected || !recorded_baseline_matches(conn, expected)? {
        return Err(AppError::Storage(format!(
            "In-place SQLite schema fingerprint {actual} does not match canonical baseline {expected}"
        )));
    }
    Ok(())
}

pub(crate) fn open_or_archive_canonical(
    path: &Path,
) -> AppResult<(Connection, Option<LegacyArchiveNotice>)> {
    let mut conn = Connection::open(path).db()?;
    if is_empty_database(&conn)? {
        apply_baseline(&mut conn)?;
        return Ok((conn, None));
    }
    let expected = SchemaFingerprint::canonical().clone();
    let mut actual = SchemaFingerprint::compute(&conn)?;
    if actual != expected && upgrade_known_schema(&mut conn, &actual)? {
        actual = SchemaFingerprint::compute(&conn)?;
    }
    if actual == expected && recorded_baseline_matches(&conn, &expected)? {
        return Ok((conn, None));
    }
    let legacy_conversation_count = count_legacy_conversations(&conn)?;
    if let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        tracing::debug!(target: "noexp::migrations", error = %err, "WAL checkpoint prior to legacy database archival skipped");
    }
    drop(conn);

    let backup_path = archive_database_files(path)?;
    tracing::warn!(
        target: "noexp::migrations",
        code = "STO-044",
        db = %path.display(),
        backup = %backup_path.display(),
        actual_fingerprint = %actual.as_str(),
        expected_fingerprint = %expected.as_str(),
        legacy_conversations = legacy_conversation_count,
        "Incompatible SQLite schema archived to backup before initializing canonical baseline"
    );
    let mut fresh = Connection::open(path).db()?;
    apply_baseline(&mut fresh)?;
    Ok((
        fresh,
        Some(LegacyArchiveNotice {
            backup_path,
            actual_fingerprint: actual,
            expected_fingerprint: expected,
            legacy_conversation_count,
        }),
    ))
}

fn recorded_baseline_matches(conn: &Connection, expected: &SchemaFingerprint) -> AppResult<bool> {
    let rec: Option<(u32, String)> = conn
        .query_row(
            "SELECT version, fingerprint FROM schema_baseline WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .db()?;
    Ok(matches!(rec, Some((v, fp)) if v == BASELINE_SCHEMA_VERSION && fp == expected.as_str()))
}

fn count_legacy_conversations(conn: &Connection) -> AppResult<usize> {
    let has: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'conversations')",
            [],
            |r| r.get(0),
        )
        .db()?;
    if !has {
        return Ok(0);
    }
    Ok(conn
        .query_row("SELECT COUNT(*) FROM conversations", [], |r| {
            r.get::<_, i64>(0)
        })
        .map(|c| usize::try_from(c.max(0)).unwrap_or(0))
        .unwrap_or(0))
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut raw = OsString::from(base.as_os_str());
    raw.push(suffix);
    PathBuf::from(raw)
}

fn archive_database_files(path: &Path) -> AppResult<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| AppError::InvalidInput("SQLite database path must name a file".into()))?
        .to_string_lossy();
    let ts_ms = Utc::now().timestamp_millis().max(0);
    let first = parent.join(format!("{file_name}.bak.{ts_ms}"));
    let backup_path = if !first.exists() {
        first
    } else {
        (1..=10_000_u32)
            .map(|seq| parent.join(format!("{file_name}.bak.{ts_ms}-{seq}")))
            .find(|c| !c.exists())
            .ok_or_else(|| {
                AppError::Storage(format!(
                    "Exhausted backup filenames for '{}'",
                    path.display()
                ))
            })?
    };
    fs::rename(path, &backup_path)?;
    let wal_path = sidecar_path(path, "-wal");
    if wal_path.exists() {
        if fs::metadata(&wal_path)?.len() > 0 {
            fs::rename(&wal_path, sidecar_path(&backup_path, "-wal"))?;
        } else {
            fs::remove_file(&wal_path)?;
        }
    }
    let shm_path = sidecar_path(path, "-shm");
    if shm_path.exists() {
        fs::remove_file(&shm_path)?;
    }
    Ok(backup_path)
}

fn quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn is_bare_sql_ident(ident: &str) -> bool {
    let mut bytes = ident.bytes();
    bytes
        .next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn normalize_sql(sql: &str) -> String {
    let bytes = sql.trim().trim_end_matches(';').trim().as_bytes();
    let (mut tokens, mut i) = (Vec::<String>::new(), 0);
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'\'' || b == b'"' {
            let (quote, start) = (b, i);
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if i + 1 < bytes.len() && bytes[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            if quote == b'"' && i - start >= 2 && bytes[i - 1] == b'"' {
                let unescaped = sql[start + 1..i - 1].replace("\"\"", "\"");
                if is_bare_sql_ident(&unescaped) {
                    tokens.push(unescaped.to_ascii_uppercase());
                    continue;
                }
            }
            tokens.push(sql[start..i].to_string());
        } else if matches!(b, b'(' | b')' | b',') {
            tokens.push((b as char).to_string());
            i += 1;
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'\'' | b'"' | b'(' | b')' | b',')
            {
                i += 1;
            }
            tokens.push(sql[start..i].to_ascii_uppercase());
        }
    }
    let mut out = String::with_capacity(sql.len());
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev = tokens[idx - 1].as_str();
            if !(prev == "(" || tok == ")" || tok == "," || (tok == "(" && prev == "CHECK")) {
                out.push(' ');
            }
        }
        out.push_str(tok);
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn table_has_column(
    conn: &Connection,
    table: &str,
    column_name: &str,
) -> AppResult<bool> {
    Ok(query_vec(
        conn,
        &format!("PRAGMA table_info({})", quote_ident(table)),
        [],
        |r| r.col::<String>(1),
    )?
    .iter()
    .any(|c| c == column_name))
}

// Upgrade only the exact previously shipped schemas; arbitrary drift still follows the
// existing archive path. The new tables and fingerprint are one atomic transaction.
fn upgrade_known_schema(conn: &mut Connection, actual: &SchemaFingerprint) -> AppResult<bool> {
    let baseline = Connection::open_in_memory().db()?;
    baseline.execute_batch(BASELINE_DDL).db()?;
    let baseline_fp = SchemaFingerprint::compute(&baseline)?;
    drop(baseline);

    let baseline_history = Connection::open_in_memory().db()?;
    baseline_history.execute_batch(BASELINE_DDL).db()?;
    baseline_history.execute_batch(HISTORY_DDL).db()?;
    let history_fp = SchemaFingerprint::compute(&baseline_history)?;
    drop(baseline_history);

    let (previous_fp, applies_history) = if *actual == baseline_fp {
        (&baseline_fp, true)
    } else if *actual == history_fp {
        (&history_fp, false)
    } else {
        return Ok(false);
    };
    if !recorded_baseline_matches(conn, previous_fp)? {
        return Ok(false);
    }
    let tx = conn.transaction().db()?;
    if applies_history {
        tx.execute_batch(HISTORY_DDL).db()?;
    }
    tx.execute_batch(PROVIDERS_DDL).db()?;
    tx.execute(
        "UPDATE schema_baseline SET fingerprint = ?1 WHERE id = 1",
        [SchemaFingerprint::canonical().as_str()],
    )
    .db()?;
    tx.commit().db()?;
    Ok(true)
}
