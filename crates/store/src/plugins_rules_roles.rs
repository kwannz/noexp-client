//! 职责：管理插件清单/工具（`plugins`、`plugin_tools`）、用户守护规则/豁免（`user_guard_rules`、`guard_rule_exceptions`）与自定义子角色（`custom_agent_roles`）的 SQLite CRUD。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::json_column::decode_strict` 与 `kernel` 对应契约类型。
//! 核心不变量/约束：用户规则动作严格限制为 `ask|deny`；插件工具更新与插件记录保持事务一致。

use kernel::{
    AppError, AppResult, CustomRoleConfig, GuardRuleException, PluginManifest, PluginRecord,
    PluginStatus, PluginToolInfo, UserGuardRule, UserRuleAction,
};
use rusqlite::{params, Connection, Row};
use serde_json::Value;

use crate::json_column::decode_strict;
use crate::repo::{
    exec_bool, id_or_new, now_iso, query_one, query_vec, require_non_empty, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const PLUGIN_COLS: &str = "id, name, version, description, command, args_json, entry_path, env_allowlist_json, manifest_hash, entry_hash, status, last_error, updated_at";

const RULE_REPO: SqliteRepo<UserGuardRule> = SqliteRepo {
    table: "user_guard_rules",
    pk: "id",
    cols: "id, name, target, pattern, action, enabled, updated_at",
    order_by: "updated_at DESC, id ASC",
    label: "User rule",
    map: map_rule,
};

const EXCEPTION_REPO: SqliteRepo<GuardRuleException> = SqliteRepo {
    table: "guard_rule_exceptions",
    pk: "id",
    cols: "id, rule_id, scope, note, created_at",
    order_by: "created_at DESC, id ASC",
    label: "Guard rule exception",
    map: map_exception,
};

const ROLE_REPO: SqliteRepo<CustomRoleConfig> = SqliteRepo {
    table: "custom_agent_roles",
    pk: "id",
    cols: "id, name, description, system_prompt, allowed_tools_json, max_tool_steps, max_duration_secs, updated_at",
    order_by: "name ASC, id ASC",
    label: "Custom role",
    map: map_role,
};

fn plugin_status_str(status: PluginStatus) -> &'static str {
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

fn rule_action_str(action: UserRuleAction) -> &'static str {
    match action {
        UserRuleAction::Ask => "ask",
        UserRuleAction::Deny => "deny",
    }
}

fn parse_rule_action(raw: &str) -> AppResult<UserRuleAction> {
    match raw {
        "ask" => Ok(UserRuleAction::Ask),
        "deny" => Ok(UserRuleAction::Deny),
        other => Err(AppError::Storage(format!(
            "Invalid user_guard_rules.action '{other}' (only ask|deny allowed)"
        ))),
    }
}

fn load_plugin_tools(conn: &Connection, plugin_id: &str) -> AppResult<Vec<PluginToolInfo>> {
    query_vec(
        conn,
        "SELECT plugin_id, name, description, input_schema_json, auto_approve FROM plugin_tools WHERE plugin_id = ?1 ORDER BY name ASC",
        params![plugin_id],
        |r| {
            let schema_raw: String = r.col(3)?;
            Ok(PluginToolInfo {
                plugin_id: r.col(0)?,
                name: r.col(1)?,
                description: r.col(2)?,
                input_schema: serde_json::from_str(&schema_raw)
                    .unwrap_or_else(|_| Value::Object(Default::default())),
                auto_approve: r.bool_col(4)?,
            })
        },
    )
}

fn map_plugin(conn: &Connection, row: &Row<'_>) -> AppResult<PluginRecord> {
    let id: String = row.col(0)?;
    let tools = load_plugin_tools(conn, &id)?;
    Ok(PluginRecord {
        manifest: PluginManifest {
            id,
            name: row.col(1)?,
            version: row.col(2)?,
            description: row.col(3)?,
            command: row.col(4)?,
            args: decode_strict(&row.col::<String>(5)?, "plugins.args_json")?,
            entry_path: row.col(6)?,
            env_allowlist: decode_strict(&row.col::<String>(7)?, "plugins.env_allowlist_json")?,
            manifest_hash: row.col(8)?,
            entry_hash: row.col(9)?,
        },
        status: parse_plugin_status(&row.col::<String>(10)?),
        last_error: row.col(11)?,
        updated_at: row.col(12)?,
        tools,
    })
}

fn map_rule(row: &Row<'_>) -> AppResult<UserGuardRule> {
    Ok(UserGuardRule {
        id: row.col(0)?,
        name: row.col(1)?,
        target: row.col(2)?,
        pattern: row.col(3)?,
        action: parse_rule_action(&row.col::<String>(4)?)?,
        enabled: row.bool_col(5)?,
        updated_at: row.col(6)?,
    })
}

fn map_exception(row: &Row<'_>) -> AppResult<GuardRuleException> {
    Ok(GuardRuleException {
        id: row.col(0)?,
        rule_id: row.col(1)?,
        scope: row.col(2)?,
        note: row.col(3)?,
        created_at: row.col(4)?,
    })
}

fn map_role(row: &Row<'_>) -> AppResult<CustomRoleConfig> {
    Ok(CustomRoleConfig {
        id: row.col(0)?,
        name: row.col(1)?,
        description: row.col(2)?,
        system_prompt: row.col(3)?,
        allowed_tools: decode_strict(
            &row.col::<String>(4)?,
            "custom_agent_roles.allowed_tools_json",
        )?,
        max_tool_steps: row.col::<i64>(5)?.max(1) as u32,
        max_duration_secs: row.col::<i64>(6)?.max(5) as u64,
        updated_at: row.col(7)?,
    })
}

impl SqliteStore {
    pub fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> {
        let sql = format!("SELECT {PLUGIN_COLS} FROM plugins ORDER BY name ASC, id ASC");
        self.with_conn(|c| query_vec(c, &sql, [], |r| map_plugin(c, r)))
    }

    pub fn get_plugin(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let sql = format!("SELECT {PLUGIN_COLS} FROM plugins WHERE id = ?1");
        self.with_conn(|c| {
            query_one(
                c,
                &sql,
                params![plugin_id],
                || format!("Plugin not found: {plugin_id}"),
                |r| map_plugin(c, r),
            )
        })
    }

    pub fn upsert_plugin(&self, record: &PluginRecord) -> AppResult<PluginRecord> {
        let id = require_non_empty(&record.manifest.id, "Plugin manifest id cannot be empty")?
            .to_string();
        let args_json = serde_json::to_string(&record.manifest.args)?;
        let env_json = serde_json::to_string(&record.manifest.env_allowlist)?;
        let now = now_iso();
        self.in_tx(|tx| {
            let m = &record.manifest;
            tx.execute(
                "INSERT INTO plugins (
                    id, name, version, description, command, args_json, entry_path,
                    env_allowlist_json, manifest_hash, entry_hash, status, last_error, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name, version = excluded.version, description = excluded.description,
                    command = excluded.command, args_json = excluded.args_json, entry_path = excluded.entry_path,
                    env_allowlist_json = excluded.env_allowlist_json, manifest_hash = excluded.manifest_hash,
                    entry_hash = excluded.entry_hash, status = excluded.status,
                    last_error = excluded.last_error, updated_at = excluded.updated_at",
                params![
                    id, m.name.trim(), m.version.trim(), m.description.trim(), m.command.trim(),
                    args_json, m.entry_path.trim(), env_json, m.manifest_hash.trim(),
                    m.entry_hash.trim(), plugin_status_str(record.status), record.last_error.as_deref(), now,
                ],
            )
            .db()?;
            tx.execute("DELETE FROM plugin_tools WHERE plugin_id = ?1", params![id]).db()?;
            for tool in &record.tools {
                tx.execute(
                    "INSERT INTO plugin_tools (plugin_id, name, description, input_schema_json, auto_approve) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, tool.name.trim(), tool.description.trim(), serde_json::to_string(&tool.input_schema)?, i64::from(tool.auto_approve)],
                )
                .db()?;
            }
            Ok(())
        })?;
        self.get_plugin(&id)
    }

    pub fn delete_plugin(&self, plugin_id: &str) -> AppResult<bool> {
        self.with_conn(|c| {
            c.execute(
                "DELETE FROM plugin_tools WHERE plugin_id = ?1",
                params![plugin_id],
            )
            .db()?;
            exec_bool(c, "DELETE FROM plugins WHERE id = ?1", params![plugin_id])
        })
    }

    pub fn set_plugin_tool_auto_approve(
        &self,
        plugin_id: &str,
        tool_name: &str,
        auto_approve: bool,
    ) -> AppResult<PluginRecord> {
        self.with_conn(|c| {
            if !exec_bool(
                c,
                "UPDATE plugin_tools SET auto_approve = ?1 WHERE plugin_id = ?2 AND name = ?3",
                params![i64::from(auto_approve), plugin_id, tool_name],
            )? {
                return Err(AppError::NotFound(format!(
                    "Plugin tool '{plugin_id}/{tool_name}' not found"
                )));
            }
            c.execute(
                "UPDATE plugins SET updated_at = ?1 WHERE id = ?2",
                params![now_iso(), plugin_id],
            )
            .db()?;
            Ok(())
        })?;
        self.get_plugin(plugin_id)
    }

    pub fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>> {
        self.with_conn(|c| RULE_REPO.list(c))
    }

    pub fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule> {
        let pattern = require_non_empty(&rule.pattern, "User rule pattern cannot be empty")?;
        let saved = UserGuardRule {
            id: id_or_new(&rule.id, "urule-"),
            name: rule.name.trim().to_string(),
            target: rule.target.trim().to_string(),
            pattern: pattern.to_string(),
            action: rule.action,
            enabled: rule.enabled,
            updated_at: now_iso(),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO user_guard_rules (id, name, target, pattern, action, enabled, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name, target = excluded.target, pattern = excluded.pattern,
                    action = excluded.action, enabled = excluded.enabled, updated_at = excluded.updated_at",
                params![saved.id, saved.name, saved.target, saved.pattern, rule_action_str(saved.action), i64::from(saved.enabled), saved.updated_at],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        self.with_conn(|c| RULE_REPO.delete(c, rule_id))
    }

    pub fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>> {
        self.with_conn(|c| EXCEPTION_REPO.list(c))
    }

    pub fn save_guard_rule_exception(
        &self,
        ex: &GuardRuleException,
    ) -> AppResult<GuardRuleException> {
        let (rule_id, scope) = (ex.rule_id.trim(), ex.scope.trim());
        if rule_id.is_empty() || scope.is_empty() {
            return Err(AppError::InvalidInput(
                "Rule exception requires non-empty ruleId and scope".into(),
            ));
        }
        let saved = GuardRuleException {
            id: id_or_new(&ex.id, "ex-"),
            rule_id: rule_id.to_string(),
            scope: scope.to_string(),
            note: ex.note.trim().to_string(),
            created_at: now_iso(),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO guard_rule_exceptions (id, rule_id, scope, note, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET rule_id = excluded.rule_id, scope = excluded.scope, note = excluded.note",
                params![saved.id, saved.rule_id, saved.scope, saved.note, saved.created_at],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn delete_guard_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        self.with_conn(|c| EXCEPTION_REPO.delete(c, exception_id))
    }

    pub fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()> {
        self.in_tx(|tx| {
            tx.execute("DELETE FROM user_guard_rules", []).db()?;
            tx.execute("DELETE FROM guard_rule_exceptions", []).db()?;
            Ok(())
        })
    }

    pub fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>> {
        self.with_conn(|c| ROLE_REPO.list(c))
    }

    pub fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        let saved = CustomRoleConfig {
            id: id_or_new(&role.id, "role-"),
            name: role.name.trim().to_string(),
            description: role.description.trim().to_string(),
            system_prompt: role.system_prompt.trim().to_string(),
            allowed_tools: role.allowed_tools.clone(),
            max_tool_steps: role.max_tool_steps,
            max_duration_secs: role.max_duration_secs,
            updated_at: now_iso(),
        };
        let tools_json = serde_json::to_string(&saved.allowed_tools)?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO custom_agent_roles (
                    id, name, description, system_prompt, allowed_tools_json, max_tool_steps, max_duration_secs, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name, description = excluded.description, system_prompt = excluded.system_prompt,
                    allowed_tools_json = excluded.allowed_tools_json, max_tool_steps = excluded.max_tool_steps,
                    max_duration_secs = excluded.max_duration_secs, updated_at = excluded.updated_at",
                params![
                    saved.id, saved.name, saved.description, saved.system_prompt, tools_json,
                    i64::from(saved.max_tool_steps), saved.max_duration_secs as i64, saved.updated_at,
                ],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn delete_custom_role(&self, role_id: &str) -> AppResult<bool> {
        self.with_conn(|c| ROLE_REPO.delete(c, role_id))
    }
}
