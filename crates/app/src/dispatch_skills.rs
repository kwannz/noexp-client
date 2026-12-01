//! Skill Library and Conversation Tag command handlers (`crates/app/src/dispatch_skills.rs`).

use kernel::{AppResult, Conversation, ScenarioPreset};

use crate::wiring::AppContext;

impl AppContext {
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
