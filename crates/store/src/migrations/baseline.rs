// 职责：定义 v0.1.0 唯一规范 SQLite 基线 DDL（含 Tier 1 `pi` JSONL v3 投影表、Tier 2 产品元数据表、schema_baseline 与显式索引）。
// 边界与依赖：仅被 `crates/store/src/migrations/mod.rs` 在空库初始化与规范指纹计算时调用，不依赖外部模块。
// 核心不变量/约束：Tier 1 投影表（`pi_projection_cursors`、`pi_entries`、`pi_prompts`）与 Tier 2 权威业务表结构、CHECK 约束、外键级联及唯一索引确定性一致。

pub(super) const BASELINE_DDL: &str = "
CREATE TABLE schema_baseline (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    initialized_at TEXT NOT NULL
);

CREATE TABLE ssh_hosts (
    id TEXT PRIMARY KEY,
    alias TEXT NOT NULL,
    label TEXT NOT NULL,
    read_only_mode INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL,
    remote_dir TEXT
);

CREATE TABLE conversations (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    active_model TEXT NOT NULL,
    preset_id TEXT,
    root_message_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    browser_profile_id TEXT,
    browser_control_state TEXT NOT NULL DEFAULT 'idle',
    tags_json TEXT NOT NULL DEFAULT '[]',
    permission_mode TEXT NOT NULL DEFAULT 'supervised',
    workspace_root TEXT,
    worktree_path TEXT,
    worktree_branch TEXT,
    reasoning_effort TEXT NOT NULL DEFAULT 'default',
    browser_space_id TEXT,
    workspace_creation_pending INTEGER NOT NULL DEFAULT 0 CHECK (workspace_creation_pending IN (0, 1)),
    parent_conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
    fork_message_id TEXT,
    context_end_message_id TEXT,
    workspace_owner_id TEXT REFERENCES conversations(id) ON DELETE RESTRICT,
    workspace_creation_token BLOB CHECK (workspace_creation_token IS NULL OR (typeof(workspace_creation_token) = 'blob' AND length(workspace_creation_token) = 16)),
    ssh_profile_id TEXT REFERENCES ssh_hosts(id) ON DELETE SET NULL,
    context_epoch INTEGER NOT NULL DEFAULT 0,
    pi_session_file TEXT,
    pi_session_id TEXT
);

CREATE INDEX conversations_parent
    ON conversations(parent_conversation_id);

CREATE INDEX conversations_workspace_owner
    ON conversations(workspace_owner_id);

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
    reasoning_duration_ms INTEGER,
    muted_from_context INTEGER NOT NULL DEFAULT 0,
    attachments_json TEXT NOT NULL DEFAULT '[]',
    token_usage_json TEXT,
    created_at TEXT NOT NULL,
    token_count INTEGER NOT NULL DEFAULT 0,
    bot_id TEXT,
    FOREIGN KEY(conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE INDEX idx_message_nodes_conversation_id
    ON message_nodes(conversation_id);

CREATE TABLE global_config (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    gateway_base_url TEXT NOT NULL,
    api_key TEXT NOT NULL,
    global_user_rules TEXT NOT NULL,
    default_model TEXT NOT NULL,
    max_self_heal_retries INTEGER NOT NULL,
    default_permission_mode TEXT NOT NULL DEFAULT 'supervised',
    command_allow_prefixes_json TEXT NOT NULL DEFAULT '[]',
    command_deny_prefixes_json TEXT NOT NULL DEFAULT '[]',
    strict_grounding INTEGER NOT NULL DEFAULT 0,
    auxiliary_model TEXT,
    commit_model TEXT,
    default_reasoning_effort TEXT NOT NULL DEFAULT 'default',
    commit_style TEXT NOT NULL DEFAULT 'repo_conventions',
    gateway_transport TEXT NOT NULL DEFAULT 'websocket' CHECK (gateway_transport IN ('websocket','http')),
    gateway_migration_notice INTEGER NOT NULL DEFAULT 0,
    gateway_key_needs_replacement INTEGER NOT NULL DEFAULT 0,
    compaction_settings_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE scenario_presets (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    subtitle TEXT NOT NULL,
    icon TEXT NOT NULL,
    system_prompt TEXT NOT NULL,
    enabled_tools_json TEXT NOT NULL,
    default_model TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    builtin_version INTEGER NOT NULL DEFAULT 0,
    is_custom INTEGER NOT NULL DEFAULT 0,
    category TEXT NOT NULL DEFAULT 'general',
    tags_json TEXT NOT NULL DEFAULT '[]',
    version TEXT NOT NULL DEFAULT '1.0.0',
    recommended_role TEXT,
    allowed_tools_json TEXT NOT NULL DEFAULT '[]',
    checklist_json TEXT NOT NULL DEFAULT '[]',
    usage_count INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE offloaded_refs (
    ref_id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    preview TEXT NOT NULL,
    content TEXT NOT NULL,
    total_chars INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE INDEX idx_offloaded_refs_conversation_id
    ON offloaded_refs(conversation_id);

CREATE TABLE run_trace (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    parent_run_id TEXT,
    conversation_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    ts TEXT NOT NULL,
    phase TEXT NOT NULL,
    turn INTEGER NOT NULL DEFAULT 0,
    attempt INTEGER NOT NULL DEFAULT 0,
    step INTEGER NOT NULL DEFAULT 0,
    role TEXT,
    event TEXT NOT NULL,
    error_code TEXT,
    summary TEXT NOT NULL
);

CREATE UNIQUE INDEX idx_run_trace_run_id
    ON run_trace(run_id, seq);

CREATE INDEX idx_run_trace_conversation_id
    ON run_trace(conversation_id, id DESC);

CREATE INDEX idx_run_trace_ts
    ON run_trace(ts);

CREATE TABLE compaction_segments (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    level TEXT NOT NULL CHECK (level = 'summary'),
    start_message_id TEXT NOT NULL,
    end_message_id TEXT NOT NULL,
    message_count INTEGER NOT NULL DEFAULT 0,
    original_tokens INTEGER NOT NULL DEFAULT 0,
    compacted_tokens INTEGER NOT NULL DEFAULT 0,
    saved_tokens INTEGER NOT NULL DEFAULT 0,
    summary_text TEXT NOT NULL,
    restored INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_compaction_segments_conv
    ON compaction_segments(conversation_id, created_at);

CREATE TABLE palaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    backend TEXT NOT NULL DEFAULT 'embedded_sqlite',
    external_url TEXT,
    embedding_model TEXT NOT NULL DEFAULT 'text-embedding-3-small',
    embedding_dim INTEGER NOT NULL DEFAULT 1536,
    chunk_size INTEGER NOT NULL DEFAULT 800,
    chunk_overlap INTEGER NOT NULL DEFAULT 120,
    keyword_only INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE conversation_palace_mounts (
    conversation_id TEXT NOT NULL,
    palace_id TEXT NOT NULL,
    mounted_at TEXT NOT NULL,
    PRIMARY KEY (conversation_id, palace_id),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE,
    FOREIGN KEY (palace_id) REFERENCES palaces(id) ON DELETE CASCADE
);

CREATE TABLE conversation_site_permissions (
    conversation_id TEXT NOT NULL,
    origin TEXT NOT NULL,
    granted_at TEXT NOT NULL,
    PRIMARY KEY (conversation_id, origin),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE TABLE conversation_capabilities (
    conversation_id TEXT NOT NULL,
    capability TEXT NOT NULL,
    granted_at TEXT NOT NULL,
    PRIMARY KEY (conversation_id, capability),
    FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE TABLE plugins (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    description TEXT NOT NULL,
    command TEXT NOT NULL,
    args_json TEXT NOT NULL DEFAULT '[]',
    entry_path TEXT NOT NULL,
    env_allowlist_json TEXT NOT NULL DEFAULT '[]',
    manifest_hash TEXT NOT NULL DEFAULT '',
    entry_hash TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'manifest_pending',
    last_error TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE plugin_tools (
    plugin_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    input_schema_json TEXT NOT NULL DEFAULT '{}',
    auto_approve INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, name),
    FOREIGN KEY (plugin_id) REFERENCES plugins(id) ON DELETE CASCADE
);

CREATE TABLE user_guard_rules (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    target TEXT NOT NULL,
    pattern TEXT NOT NULL,
    action TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);

CREATE TABLE guard_rule_exceptions (
    id TEXT PRIMARY KEY,
    rule_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE INDEX idx_guard_rule_exceptions_rule
    ON guard_rule_exceptions (rule_id);

CREATE TABLE custom_agent_roles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    system_prompt TEXT NOT NULL,
    allowed_tools_json TEXT NOT NULL DEFAULT '[]',
    max_tool_steps INTEGER NOT NULL DEFAULT 8,
    max_duration_secs INTEGER NOT NULL DEFAULT 120,
    updated_at TEXT NOT NULL
);

CREATE TABLE telemetry_config (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    mode TEXT NOT NULL DEFAULT 'off',
    endpoint TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE feedback_reports (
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

CREATE INDEX idx_feedback_status_created
    ON feedback_reports (status, created_at DESC);

CREATE TABLE telemetry_events (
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

CREATE INDEX idx_telemetry_created
    ON telemetry_events (created_at DESC);

CREATE INDEX idx_telemetry_error_code
    ON telemetry_events (error_code, source_file, source_line);

CREATE TABLE schedule_jobs (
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
    updated_at TEXT NOT NULL,
    timeout_secs INTEGER
);

CREATE TABLE schedule_runs (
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

CREATE INDEX idx_schedule_runs_job_started
    ON schedule_runs (job_id, started_at DESC);

CREATE TABLE todo_items (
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

CREATE TABLE work_tasks (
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

CREATE INDEX idx_work_tasks_parent
    ON work_tasks (parent_id, updated_at DESC);

CREATE TABLE version_milestones (
    version TEXT PRIMARY KEY,
    tag TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    released_at TEXT NOT NULL,
    changes_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE git_checkpoints (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    label TEXT NOT NULL,
    snapshot_ref TEXT NOT NULL,
    files_changed INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_git_checkpoints_conv
    ON git_checkpoints (conversation_id, created_at DESC);

CREATE TABLE workflow_states (
    conversation_id TEXT PRIMARY KEY,
    stage TEXT NOT NULL DEFAULT 'plan',
    summary TEXT NOT NULL DEFAULT '',
    steps_json TEXT NOT NULL DEFAULT '[]',
    grounding_warnings_json TEXT NOT NULL DEFAULT '[]',
    read_files_json TEXT NOT NULL DEFAULT '[]',
    verified_commands_json TEXT NOT NULL DEFAULT '[]',
    updated_at TEXT NOT NULL,
    verification_json TEXT NOT NULL DEFAULT '[]',
    open_questions_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE terminal_history (
    exec_id TEXT PRIMARY KEY,
    conversation_id TEXT,
    cwd TEXT NOT NULL,
    command TEXT NOT NULL,
    exit_code INTEGER NOT NULL,
    stdout TEXT NOT NULL DEFAULT '',
    stderr TEXT NOT NULL DEFAULT '',
    offloaded_ref_id TEXT,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_terminal_history_conv
    ON terminal_history (conversation_id, created_at DESC);

CREATE TABLE runs (
    run_id TEXT PRIMARY KEY,
    parent_run_id TEXT,
    conversation_id TEXT NOT NULL,
    assistant_message_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    phase TEXT NOT NULL,
    last_tool_name TEXT,
    last_tool_status TEXT,
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    ended_at TEXT
);

CREATE INDEX idx_runs_phase ON runs(phase);

CREATE INDEX idx_runs_conv_phase ON runs(conversation_id, phase);

CREATE TABLE hook_approvals (
    workspace_root TEXT PRIMARY KEY,
    config_sha256 TEXT NOT NULL,
    approved_at TEXT NOT NULL
);

CREATE TABLE fanout_sessions (
    session_id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    workspace_root TEXT NOT NULL,
    prompt TEXT NOT NULL,
    base_checkpoint_id TEXT NOT NULL,
    base_sha TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running',
    merged_branch_id TEXT,
    pre_merge_checkpoint_id TEXT,
    merge_outcome_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_fanout_sessions_conv
    ON fanout_sessions (conversation_id, updated_at DESC);

CREATE INDEX idx_fanout_sessions_status
    ON fanout_sessions (status);

CREATE TABLE fanout_branches (
    branch_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    model_id TEXT NOT NULL,
    branch_name TEXT NOT NULL,
    worktree_path TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    reply TEXT NOT NULL DEFAULT '',
    error TEXT,
    verification_status TEXT NOT NULL DEFAULT 'pending',
    diff TEXT NOT NULL DEFAULT '',
    changed_files_json TEXT NOT NULL DEFAULT '[]',
    prompt_tokens INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    reported_usage_json TEXT,
    FOREIGN KEY (session_id) REFERENCES fanout_sessions(session_id) ON DELETE CASCADE
);

CREATE INDEX idx_fanout_branches_session
    ON fanout_branches (session_id, position ASC);

CREATE TABLE queued_messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    content TEXT NOT NULL,
    attachments_json TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL DEFAULT 'pending',
    dispatched_run_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_queued_messages_conv_status_created
    ON queued_messages(conversation_id, status, created_at);

CREATE INDEX idx_queued_messages_dispatched_run
    ON queued_messages(dispatched_run_id);

CREATE TABLE conversation_queue_state (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    paused INTEGER NOT NULL DEFAULT 0,
    pause_reason TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE conversation_file_edit_grants (
    conversation_id TEXT PRIMARY KEY,
    granted_at TEXT NOT NULL
);

CREATE TABLE workspace_skill_approvals (
    workspace_root TEXT NOT NULL,
    skill_name TEXT NOT NULL,
    skill_sha256 TEXT NOT NULL,
    approved_at TEXT NOT NULL,
    PRIMARY KEY (workspace_root, skill_name)
);

CREATE TABLE recent_workspaces (
    visit_id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE
);

CREATE TABLE abandoned_workspace_receipts (
    token BLOB PRIMARY KEY NOT NULL CHECK (typeof(token) = 'blob' AND length(token) = 16),
    path TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE conversation_drafts (
    conversation_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    text TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision BETWEEN 1 AND 4294967295)
);

CREATE TABLE model_directory (
    model_id TEXT PRIMARY KEY NOT NULL,
    synced_at TEXT NOT NULL
);

CREATE TABLE conversation_bots (
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    model_id TEXT NOT NULL,
    role TEXT,
    reasoning_effort TEXT NOT NULL,
    position INTEGER NOT NULL,
    palace_id TEXT,
    PRIMARY KEY (conversation_id, id)
);

CREATE TABLE request_usage (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE,
    input_tokens INTEGER,
    cached_tokens INTEGER,
    output_tokens INTEGER,
    reasoning_tokens INTEGER,
    total_tokens INTEGER,
    context_epoch INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    prompt_cache_key TEXT NOT NULL DEFAULT 'not_sent' CHECK (prompt_cache_key IN ('not_sent', 'sent', 'rejected'))
);

CREATE INDEX idx_request_usage_message ON request_usage(message_id, id);

CREATE INDEX idx_request_usage_conversation ON request_usage(conversation_id);

CREATE TABLE run_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL,
    turn INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('function_call', 'function_call_output')),
    call_id TEXT NOT NULL,
    name TEXT,
    body TEXT NOT NULL,
    tokens INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_run_items_message ON run_items(message_id, id);

CREATE TABLE schedule_versions (
    job_id TEXT NOT NULL REFERENCES schedule_jobs(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    saved_at TEXT NOT NULL,
    definition TEXT NOT NULL,
    PRIMARY KEY (job_id, revision)
);

CREATE TABLE pi_projection_cursors (
    session_id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    jsonl_path TEXT NOT NULL,
    indexed_byte_offset INTEGER NOT NULL DEFAULT 0 CHECK (indexed_byte_offset >= 0),
    last_entry_id TEXT,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_pi_projection_cursors_conversation
    ON pi_projection_cursors(conversation_id, updated_at DESC);

CREATE TABLE pi_entries (
    session_id TEXT NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    entry_id TEXT NOT NULL,
    parent_entry_id TEXT,
    message_id TEXT REFERENCES message_nodes(id) ON DELETE SET NULL,
    compaction_id TEXT,
    kind TEXT NOT NULL,
    summary TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (session_id, entry_id)
);

CREATE INDEX idx_pi_entries_conversation
    ON pi_entries(conversation_id, created_at ASC);

CREATE INDEX idx_pi_entries_message
    ON pi_entries(message_id);

CREATE TABLE pi_prompts (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL,
    text_hash TEXT NOT NULL,
    disposition TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_pi_prompts_conversation
    ON pi_prompts(conversation_id, created_at ASC);
";
