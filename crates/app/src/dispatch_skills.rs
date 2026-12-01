//! Skill Library and Conversation Tag command handlers (`crates/app/src/dispatch_skills.rs`).

use serde_json::Value;

use kernel::{AppResult, Command, Conversation, ScenarioPreset};

use crate::wiring::AppContext;

impl AppContext {
    #[allow(clippy::result_large_err)]
    pub fn try_dispatch_skills(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::SaveSkillPreset { preset } => Ok(self
                .save_skill_preset(preset)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteSkillPreset { preset_id } => Ok(self
                .delete_skill_preset(&preset_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ExportSkillPresets => Ok(self
                .export_skill_presets()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ImportSkillPresets { presets } => Ok(self
                .import_skill_presets(presets)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::UpdateConversationTags {
                conversation_id,
                tags,
            } => Ok(self
                .update_conversation_tags(&conversation_id, &tags)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    pub fn save_skill_preset(&self, preset: ScenarioPreset) -> AppResult<ScenarioPreset> {
        self.store.save_preset(&preset)
    }

    pub fn delete_skill_preset(&self, preset_id: &str) -> AppResult<bool> {
        self.store.delete_preset(preset_id)
    }

    pub fn export_skill_presets(&self) -> AppResult<Vec<ScenarioPreset>> {
        self.store.list_presets()
    }

    pub fn import_skill_presets(
        &self,
        presets: Vec<ScenarioPreset>,
    ) -> AppResult<Vec<ScenarioPreset>> {
        let mut saved = Vec::with_capacity(presets.len());
        for preset in presets {
            saved.push(self.store.save_preset(&preset)?);
        }
        Ok(saved)
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        self.store.update_conversation_tags(conversation_id, tags)
    }
}
