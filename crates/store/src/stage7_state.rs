use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use serde_json::Value;
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, CustomRoleConfig, GuardRuleException, PluginManifest, PluginRecord,
    PluginStatus, PluginToolInfo, TelemetryConfig, TelemetryMode, UserGuardRule, UserRuleAction,
};

fn plugin_status_to_str(status: PluginStatus) -> &'static str {
    match status {
        PluginStatus::ManifestPending => "manifest_pending",
        PluginStatus::ToolsPending => "tools_pending",
        PluginStatus::Enabled => "enabled",
        PluginStatus::Disabled => "disabled",
        PluginStatus::Tampered => "tampered",
    }
}

fn parse_plugin_status(raw: &str) -> PluginStatus {
    match raw {
        "tools_pending" => PluginStatus::ToolsPending,
        "enabled" => PluginStatus::Enabled,
        "disabled" => PluginStatus::Disabled,
        "tampered" => PluginStatus::Tampered,
        _ => PluginStatus::ManifestPending,
    }
}

fn user_rule_action_to_str(action: UserRuleAction) -> &'static str {
    match action {
        UserRuleAction::Ask => "ask",
        UserRuleAction::Deny => "deny",
    }
}

fn parse_user_rule_action(raw: &str) -> AppResult<UserRuleAction> {
    match raw {
        "ask" => Ok(UserRuleAction::Ask),
        "deny" => Ok(UserRuleAction::Deny),
        other => Err(AppError::Storage(format!(
            "Invalid user_guard_rules.action '{other}' (only ask|deny allowed)"
        ))),
    }
}

fn telemetry_mode_to_str(mode: TelemetryMode) -> &'static str {
    match mode {
        TelemetryMode::Off => "off",
        TelemetryMode::Stats => "stats",
        TelemetryMode::FullLogs => "full_logs",
    }
}

fn parse_telemetry_mode(raw: &str) -> TelemetryMode {
    match raw {
        "stats" => TelemetryMode::Stats,
        "full_logs" => TelemetryMode::FullLogs,
        _ => TelemetryMode::Off,
    }
}

fn parse_string_vec(raw: &str, field: &str) -> AppResult<Vec<String>> {
    serde_json::from_str(raw)
        .map_err(|err| AppError::Storage(format!("Invalid JSON in {field}: {err}")))
}

fn row_to_plugin_tool(row: &Row<'_>) -> rusqlite::Result<PluginToolInfo> {
    let schema_raw: String = row.get(3)?;
    let schema: Value = serde_json::from_str(&schema_raw).unwrap_or_else(|_| Value::Object(Default::default()));
    let auto_approve: i64 = row.get(4)?;
    Ok(PluginToolInfo {
        plugin_id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        input_schema: schema,
        auto_approve: auto_approve != 0,
    })
}

fn load_plugin_tools(conn: &rusqlite::Connection, plugin_id: &str) -> AppResult<Vec<PluginToolInfo>> {
    let mut stmt = conn
        .prepare(
            "SELECT plugin_id, name, description, input_schema_json, auto_approve
             FROM plugin_tools WHERE plugin_id = ?1 ORDER BY name ASC",
        )
        .db()?;
    let rows = stmt
        .query_map(params![plugin_id], row_to_plugin_tool)
        .db()?;
    let mut tools = Vec::new();
    for item in rows {
        tools.push(item.db()?);
    }
    Ok(tools)
}

impl SqliteStore {
    pub fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, version, description, command, args_json, entry_path,
                        env_allowlist_json, manifest_hash, entry_hash, status, last_error, updated_at
                 FROM plugins ORDER BY name ASC, id ASC",
            )
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, String>(12)?,
                ))
            })
            .db()?;
        let mut records = Vec::new();
        for row in rows {
            let (
                id,
                name,
                version,
                description,
                command,
                args_json,
                entry_path,
                env_json,
                manifest_hash,
                entry_hash,
                status_raw,
                last_error,
                updated_at,
            ) = row.db()?;
            let tools = load_plugin_tools(&conn, &id)?;
            records.push(PluginRecord {
                manifest: PluginManifest {
                    id,
                    name,
                    version,
                    description,
                    command,
                    args: parse_string_vec(&args_json, "plugins.args_json")?,
                    entry_path,
                    env_allowlist: parse_string_vec(&env_json, "plugins.env_allowlist_json")?,
                    manifest_hash,
                    entry_hash,
                },
                status: parse_plugin_status(&status_raw),
                tools,
                last_error,
                updated_at,
            });
        }
        Ok(records)
    }

    pub fn get_plugin(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT id, name, version, description, command, args_json, entry_path,
                        env_allowlist_json, manifest_hash, entry_hash, status, last_error, updated_at
                 FROM plugins WHERE id = ?1",
                params![plugin_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                        row.get::<_, Option<String>>(11)?,
                        row.get::<_, String>(12)?,
                    ))
                },
            )
            .optional()
            .db()?;
        let Some((
            id,
            name,
            version,
            description,
            command,
            args_json,
            entry_path,
            env_json,
            manifest_hash,
            entry_hash,
            status_raw,
            last_error,
            updated_at,
        )) = row
        else {
            return Err(AppError::NotFound(format!("Plugin not found: {plugin_id}")));
        };
        let tools = load_plugin_tools(&conn, &id)?;
        Ok(PluginRecord {
            manifest: PluginManifest {
                id,
                name,
                version,
                description,
                command,
                args: parse_string_vec(&args_json, "plugins.args_json")?,
                entry_path,
                env_allowlist: parse_string_vec(&env_json, "plugins.env_allowlist_json")?,
                manifest_hash,
                entry_hash,
            },
            status: parse_plugin_status(&status_raw),
            tools,
            last_error,
            updated_at,
        })
    }

    pub fn upsert_plugin(&self, record: &PluginRecord) -> AppResult<PluginRecord> {
        let id = record.manifest.id.trim().to_string();
        if id.is_empty() {
            return Err(AppError::InvalidInput("Plugin manifest id cannot be empty".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        let args_json = serde_json::to_string(&record.manifest.args)?;
        let env_json = serde_json::to_string(&record.manifest.env_allowlist)?;
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT INTO plugins (
                id, name, version, description, command, args_json, entry_path,
                env_allowlist_json, manifest_hash, entry_hash, status, last_error, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                version = excluded.version,
                description = excluded.description,
                command = excluded.command,
                args_json = excluded.args_json,
                entry_path = excluded.entry_path,
                env_allowlist_json = excluded.env_allowlist_json,
                manifest_hash = excluded.manifest_hash,
                entry_hash = excluded.entry_hash,
                status = excluded.status,
                last_error = excluded.last_error,
                updated_at = excluded.updated_at",
            params![
                id,
                record.manifest.name.trim(),
                record.manifest.version.trim(),
                record.manifest.description.trim(),
                record.manifest.command.trim(),
                args_json,
                record.manifest.entry_path.trim(),
                env_json,
                record.manifest.manifest_hash.trim(),
                record.manifest.entry_hash.trim(),
                plugin_status_to_str(record.status),
                record.last_error.as_deref(),
                now,
            ],
        )
        .db()?;
        tx.execute("DELETE FROM plugin_tools WHERE plugin_id = ?1", params![id])
            .db()?;
        for tool in &record.tools {
            let schema_json = serde_json::to_string(&tool.input_schema)?;
            tx.execute(
                "INSERT INTO plugin_tools (plugin_id, name, description, input_schema_json, auto_approve)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    tool.name.trim(),
                    tool.description.trim(),
                    schema_json,
                    if tool.auto_approve { 1_i64 } else { 0_i64 },
                ],
            )
            .db()?;
        }
        tx.commit().db()?;
        drop(conn);
        self.get_plugin(&id)
    }

    pub fn delete_plugin(&self, plugin_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM plugin_tools WHERE plugin_id = ?1", params![plugin_id])
            .db()?;
        let affected = conn
            .execute("DELETE FROM plugins WHERE id = ?1", params![plugin_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn set_plugin_tool_auto_approve(
        &self,
        plugin_id: &str,
        tool_name: &str,
        auto_approve: bool,
    ) -> AppResult<PluginRecord> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE plugin_tools SET auto_approve = ?1 WHERE plugin_id = ?2 AND name = ?3",
                params![if auto_approve { 1_i64 } else { 0_i64 }, plugin_id, tool_name],
            )
            .db()?;
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Plugin tool '{plugin_id}/{tool_name}' not found"
            )));
        }
        conn.execute(
            "UPDATE plugins SET updated_at = ?1 WHERE id = ?2",
            params![now, plugin_id],
        )
        .db()?;
        drop(conn);
        self.get_plugin(plugin_id)
    }

    pub fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, target, pattern, action, enabled, updated_at
                 FROM user_guard_rules ORDER BY updated_at DESC, id ASC",
            )
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, target, pattern, action_raw, enabled, updated_at) = row.db()?;
            out.push(UserGuardRule {
                id,
                name,
                target,
                pattern,
                action: parse_user_rule_action(&action_raw)?,
                enabled: enabled != 0,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule> {
        let id = if rule.id.trim().is_empty() {
            format!("urule-{}", Uuid::new_v4().simple())
        } else {
            rule.id.trim().to_string()
        };
        if rule.pattern.trim().is_empty() {
            return Err(AppError::InvalidInput("User rule pattern cannot be empty".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        let saved = UserGuardRule {
            id: id.clone(),
            name: rule.name.trim().to_string(),
            target: rule.target.trim().to_string(),
            pattern: rule.pattern.trim().to_string(),
            action: rule.action,
            enabled: rule.enabled,
            updated_at: now,
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO user_guard_rules (id, name, target, pattern, action, enabled, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                target = excluded.target,
                pattern = excluded.pattern,
                action = excluded.action,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![
                saved.id,
                saved.name,
                saved.target,
                saved.pattern,
                user_rule_action_to_str(saved.action),
                if saved.enabled { 1_i64 } else { 0_i64 },
                saved.updated_at,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM user_guard_rules WHERE id = ?1", params![rule_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, rule_id, scope, note, created_at
                 FROM guard_rule_exceptions ORDER BY created_at DESC, id ASC",
            )
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                Ok(GuardRuleException {
                    id: row.get(0)?,
                    rule_id: row.get(1)?,
                    scope: row.get(2)?,
                    note: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn save_guard_rule_exception(&self, ex: &GuardRuleException) -> AppResult<GuardRuleException> {
        let id = if ex.id.trim().is_empty() {
            format!("ex-{}", Uuid::new_v4().simple())
        } else {
            ex.id.trim().to_string()
        };
        let rule_id = ex.rule_id.trim().to_string();
        let scope = ex.scope.trim().to_string();
        if rule_id.is_empty() || scope.is_empty() {
            return Err(AppError::InvalidInput(
                "Rule exception requires non-empty ruleId and scope".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let saved = GuardRuleException {
            id,
            rule_id,
            scope,
            note: ex.note.trim().to_string(),
            created_at: now,
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO guard_rule_exceptions (id, rule_id, scope, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                rule_id = excluded.rule_id,
                scope = excluded.scope,
                note = excluded.note",
            params![saved.id, saved.rule_id, saved.scope, saved.note, saved.created_at],
        )
        .db()?;
        Ok(saved)
    }

    pub fn delete_guard_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM guard_rule_exceptions WHERE id = ?1",
                params![exception_id],
            )
            .db()?;
        Ok(affected > 0)
    }

    pub fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        tx.execute("DELETE FROM user_guard_rules", []).db()?;
        tx.execute("DELETE FROM guard_rule_exceptions", []).db()?;
        tx.commit().db()?;
        Ok(())
    }

    pub fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, description, system_prompt, allowed_tools_json,
                        max_tool_steps, max_duration_secs, updated_at
                 FROM custom_agent_roles ORDER BY name ASC, id ASC",
            )
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, description, system_prompt, tools_json, steps, dur, updated_at) =
                row.db()?;
            out.push(CustomRoleConfig {
                id,
                name,
                description,
                system_prompt,
                allowed_tools: parse_string_vec(&tools_json, "custom_agent_roles.allowed_tools_json")?,
                max_tool_steps: steps.max(1) as u32,
                max_duration_secs: dur.max(5) as u64,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        let id = if role.id.trim().is_empty() {
            format!("role-{}", Uuid::new_v4().simple())
        } else {
            role.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let saved = CustomRoleConfig {
            id,
            name: role.name.trim().to_string(),
            description: role.description.trim().to_string(),
            system_prompt: role.system_prompt.trim().to_string(),
            allowed_tools: role.allowed_tools.clone(),
            max_tool_steps: role.max_tool_steps,
            max_duration_secs: role.max_duration_secs,
            updated_at: now,
        };
        let tools_json = serde_json::to_string(&saved.allowed_tools)?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO custom_agent_roles (
                id, name, description, system_prompt, allowed_tools_json,
                max_tool_steps, max_duration_secs, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                system_prompt = excluded.system_prompt,
                allowed_tools_json = excluded.allowed_tools_json,
                max_tool_steps = excluded.max_tool_steps,
                max_duration_secs = excluded.max_duration_secs,
                updated_at = excluded.updated_at",
            params![
                saved.id,
                saved.name,
                saved.description,
                saved.system_prompt,
                tools_json,
                i64::from(saved.max_tool_steps),
                saved.max_duration_secs as i64,
                saved.updated_at,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn delete_custom_role(&self, role_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM custom_agent_roles WHERE id = ?1", params![role_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn get_telemetry_config(&self) -> AppResult<TelemetryConfig> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT mode, endpoint, updated_at FROM telemetry_config WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .db()?;
        match row {
            Some((mode_raw, endpoint, updated_at)) => Ok(TelemetryConfig {
                mode: parse_telemetry_mode(&mode_raw),
                endpoint,
                updated_at,
            }),
            None => Ok(TelemetryConfig::default()),
        }
    }

    pub fn save_telemetry_config(&self, config: &TelemetryConfig) -> AppResult<TelemetryConfig> {
        let now = Utc::now().to_rfc3339();
        let saved = TelemetryConfig {
            mode: config.mode,
            endpoint: config.endpoint.trim().to_string(),
            updated_at: now,
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO telemetry_config (id, mode, endpoint, updated_at)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                mode = excluded.mode,
                endpoint = excluded.endpoint,
                updated_at = excluded.updated_at",
            params![telemetry_mode_to_str(saved.mode), saved.endpoint, saved.updated_at],
        )
        .db()?;
        Ok(saved)
    }
}
