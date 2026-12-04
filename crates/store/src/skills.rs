//! 职责：管理技能预设（`scenario_presets`）查询、自定义 CRUD、使用计数与对话标签持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::json_column::decode_or` 与 `kernel::{Conversation, Skill}`。
//! 核心不变量/约束：标签统一去重转小写；更新不存在的对话标签返回 `NotFound`。

use kernel::{AppError, AppResult, Conversation, Skill, SkillCategory};
use rusqlite::{params, Row};

use crate::json_column::decode_or;
use crate::repo::{exec_bool, id_or_new, now_iso, require_non_empty, RowExt, SqliteRepo};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const REPO: SqliteRepo<Skill> = SqliteRepo {
    table: "scenario_presets",
    pk: "id",
    cols: "id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model, category, tags_json, version, recommended_role, allowed_tools_json, checklist_json, usage_count, updated_at",
    order_by: "sort_order ASC, id ASC",
    label: "Skill",
    map: map_skill,
};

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

fn parse_category(raw: &str) -> SkillCategory {
    match raw {
        "research" => SkillCategory::Research,
        "development" => SkillCategory::Development,
        "operations" => SkillCategory::Operations,
        "analysis" => SkillCategory::Analysis,
        "custom" => SkillCategory::Custom,
        _ => SkillCategory::General,
    }
}

fn map_skill(row: &Row<'_>) -> AppResult<Skill> {
    Ok(Skill {
        id: row.col(0)?,
        title: row.col(1)?,
        subtitle: row.col(2)?,
        icon: row.col(3)?,
        system_prompt: row.col(4)?,
        enabled_tools: decode_or(
            &row.col::<String>(5)?,
            "scenario_presets.enabled_tools_json",
            Vec::new,
        ),
        default_model: row.col(6)?,
        category: parse_category(&row.col::<String>(7)?),
        tags: decode_or(
            &row.col::<String>(8)?,
            "scenario_presets.tags_json",
            Vec::new,
        ),
        version: row.col(9)?,
        recommended_role: row.col(10)?,
        allowed_tools: decode_or(
            &row.col::<String>(11)?,
            "scenario_presets.allowed_tools_json",
            Vec::new,
        ),
        checklist: decode_or(
            &row.col::<String>(12)?,
            "scenario_presets.checklist_json",
            Vec::new,
        ),
        usage_count: row.u32_col(13)?,
        updated_at: row.col(14)?,
    })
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
    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        self.with_conn(|c| REPO.list(c))
    }

    pub fn get_skill(&self, preset_id: &str) -> AppResult<Option<Skill>> {
        self.with_conn(|c| REPO.get_opt(c, preset_id))
    }

    pub fn save_skill(&self, preset: &Skill) -> AppResult<Skill> {
        let title = require_non_empty(&preset.title, "Skill preset title cannot be empty")?;
        let id = id_or_new(&preset.id, "skill-");
        let icon = if preset.icon.trim().is_empty() {
            "sparkles"
        } else {
            preset.icon.trim()
        };
        let version = if preset.version.trim().is_empty() {
            "1.0.0"
        } else {
            preset.version.trim()
        };
        let tools_json = serde_json::to_string(&preset.enabled_tools)?;
        let tags_json = serde_json::to_string(&normalize_tags(&preset.tags))?;
        let allowed_json = serde_json::to_string(&preset.allowed_tools)?;
        let checklist_json = serde_json::to_string(&preset.checklist)?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO scenario_presets (
                    id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                    sort_order, builtin_version, is_custom, category, tags_json, version,
                    recommended_role, allowed_tools_json, checklist_json, usage_count, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 100, 0, 1, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title, subtitle = excluded.subtitle, icon = excluded.icon,
                    system_prompt = excluded.system_prompt, enabled_tools_json = excluded.enabled_tools_json,
                    default_model = excluded.default_model, is_custom = 1, category = excluded.category,
                    tags_json = excluded.tags_json, version = excluded.version,
                    recommended_role = excluded.recommended_role, allowed_tools_json = excluded.allowed_tools_json,
                    checklist_json = excluded.checklist_json, updated_at = excluded.updated_at",
                params![
                    id, title, preset.subtitle.trim(), icon, preset.system_prompt, tools_json,
                    preset.default_model.trim(), category_str(preset.category), tags_json, version,
                    preset.recommended_role.as_deref(), allowed_json, checklist_json,
                    i64::from(preset.usage_count), now_iso(),
                ],
            )
            .db()
        })?;
        self.get_skill(&id)?
            .ok_or_else(|| AppError::Storage(format!("Saved preset disappeared: {id}")))
    }

    pub fn delete_skill(&self, preset_id: &str) -> AppResult<bool> {
        self.with_conn(|c| REPO.delete(c, preset_id))
    }

    pub fn increment_skill_usage(&self, preset_id: &str) -> AppResult<()> {
        self.with_conn(|c| {
            c.execute(
                "UPDATE scenario_presets SET usage_count = usage_count + 1, updated_at = ?2 WHERE id = ?1",
                params![preset_id, now_iso()],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        let tags_json = serde_json::to_string(&normalize_tags(tags))?;
        let updated = self.with_conn(|c| {
            exec_bool(
                c,
                "UPDATE conversations SET tags_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![tags_json, now_iso(), conversation_id],
            )
        })?;
        if !updated {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }
}
