//! SQLite persistence for Skills (`scenario_presets` custom CRUD & usage) and Conversation Tags.

use chrono::Utc;
use rusqlite::params;
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, Conversation, ScenarioPreset, SkillCategory};

pub(crate) fn category_str(cat: SkillCategory) -> &'static str {
    match cat {
        SkillCategory::General => "general",
        SkillCategory::Research => "research",
        SkillCategory::Development => "development",
        SkillCategory::Operations => "operations",
        SkillCategory::Analysis => "analysis",
        SkillCategory::Custom => "custom",
    }
}

pub(crate) fn parse_str_list(raw: &str, col: &str) -> Vec<String> {
    match serde_json::from_str::<Vec<String>>(raw) {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(code = "STO-025", column = col, error = %err, "Failed to parse JSON string list");
            Vec::new()
        }
    }
}

pub(crate) fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in tags {
        let clean = raw.trim().to_lowercase();
        if !clean.is_empty() && !out.contains(&clean) {
            out.push(clean);
        }
    }
    out
}

impl SqliteStore {
    pub fn save_preset(&self, preset: &ScenarioPreset) -> AppResult<ScenarioPreset> {
        let title = preset.title.trim();
        if title.is_empty() {
            return Err(AppError::InvalidInput(
                "Skill preset title cannot be empty".to_string(),
            ));
        }
        let id = if preset.id.trim().is_empty() {
            format!("skill-{}", Uuid::new_v4().simple())
        } else {
            preset.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let tags = normalize_tags(&preset.tags);
        let version = if preset.version.trim().is_empty() {
            "1.0.0".to_string()
        } else {
            preset.version.trim().to_string()
        };
        let tools_json = serde_json::to_string(&preset.enabled_tools)?;
        let tags_json = serde_json::to_string(&tags)?;
        let allowed_json = serde_json::to_string(&preset.allowed_tools)?;
        let checklist_json = serde_json::to_string(&preset.checklist)?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO scenario_presets (
                id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                sort_order, builtin_version, is_custom,
                category, tags_json, version, recommended_role, allowed_tools_json,
                checklist_json, usage_count, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 100, 0, 1, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                subtitle = excluded.subtitle,
                icon = excluded.icon,
                system_prompt = excluded.system_prompt,
                enabled_tools_json = excluded.enabled_tools_json,
                default_model = excluded.default_model,
                is_custom = 1,
                category = excluded.category,
                tags_json = excluded.tags_json,
                version = excluded.version,
                recommended_role = excluded.recommended_role,
                allowed_tools_json = excluded.allowed_tools_json,
                checklist_json = excluded.checklist_json,
                updated_at = excluded.updated_at",
            params![
                id,
                title,
                preset.subtitle.trim(),
                if preset.icon.trim().is_empty() {
                    "sparkles"
                } else {
                    preset.icon.trim()
                },
                preset.system_prompt,
                tools_json,
                preset.default_model.trim(),
                category_str(preset.category),
                tags_json,
                version,
                preset.recommended_role.as_deref(),
                allowed_json,
                checklist_json,
                i64::from(preset.usage_count),
                now,
            ],
        )
        .db()?;
        drop(conn);
        self.get_preset(&id)?
            .ok_or_else(|| AppError::Storage(format!("Saved preset disappeared: {id}")))
    }

    pub fn delete_preset(&self, preset_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM scenario_presets WHERE id = ?1",
                params![preset_id],
            )
            .db()?;
        Ok(affected > 0)
    }

    pub fn increment_preset_usage(&self, preset_id: &str) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE scenario_presets SET usage_count = usage_count + 1, updated_at = ?2 WHERE id = ?1",
            params![preset_id, now],
        )
        .db()?;
        Ok(())
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        let normalized = normalize_tags(tags);
        let tags_json = serde_json::to_string(&normalized)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE conversations SET tags_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![tags_json, now, conversation_id],
            )
            .db()?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }
}
