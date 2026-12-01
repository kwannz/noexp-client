//! Skill Library and Conversation Tag command handlers (`crates/app/src/dispatch_skills.rs`).

use kernel::{AppResult, Conversation, Skill};

use crate::wiring::AppContext;

impl AppContext {
    pub fn save_skill(&self, preset: Skill) -> AppResult<Skill> {
        self.store.save_skill(&preset)
    }

    pub fn delete_skill(&self, skill_id: &str) -> AppResult<bool> {
        self.store.delete_skill(skill_id)
    }

    pub fn export_skills(&self) -> AppResult<Vec<Skill>> {
        self.store.list_skills()
    }

    pub fn import_skills(
        &self,
        presets: Vec<Skill>,
    ) -> AppResult<Vec<Skill>> {
        let mut saved = Vec::with_capacity(presets.len());
        for preset in presets {
            saved.push(self.store.save_skill(&preset)?);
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
