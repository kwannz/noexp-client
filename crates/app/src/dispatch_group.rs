//! GC-01 group chat commands: members, rounds and the round stop.
use std::sync::Arc;

use kernel::{AppError, AppResult, ErrorClass, EventSink, GroupBot, GroupMessageRequest, GroupRoundStarted, MemoryBackendKind, PalaceConfig, Store as _};

use crate::wiring::AppContext;

impl AppContext {
    pub fn list_group_bots(&self, conversation_id: &str) -> AppResult<Vec<GroupBot>> {
        self.store.list_group_bots(conversation_id)
    }

    /// Saves members only when every model is in the current key's directory and every role exists.
    /// GC-02: each member keeps its own memory palace; a new member gets one, created here.
    pub async fn save_group_bots(&self, conversation_id: &str, mut bots: Vec<GroupBot>) -> AppResult<Vec<GroupBot>> {
        let config = self.store.get_config()?;
        let directory = self.model_client.sync_gateway_models(&config).await?;
        for bot in &bots {
            if !directory.iter().any(|model| model.id == bot.model_id.trim()) {
                return Err(AppError::coded("NET-011", ErrorClass::UserFixable, format!(
                    "{} is not in the NOEXP model directory for this key", bot.model_id.trim(),
                )));
            }
            if let Some(role) = bot.role.as_deref().filter(|role| !role.trim().is_empty()) {
                core::run::role_resolution::resolve_agent_role(self.store.as_ref(), role)?;
            }
        }
        for bot in &bots {
            if let Some(palace) = bot.palace_id.as_deref().filter(|id| !id.trim().is_empty()) {
                self.store.get_palace(palace.trim())?;
            }
        }
        let mut created = Vec::new();
        for bot in &mut bots {
            if bot.palace_id.as_deref().is_some_and(|id| !id.trim().is_empty()) {
                continue;
            }
            let palace = self.memory.save_palace(&PalaceConfig {
                id: String::new(), name: format!("{} · {}", bot.name.trim(), bot.model_id.trim()), backend: MemoryBackendKind::EmbeddedSqlite,
                external_url: None, external_api_key: None, has_external_api_key: false, embedding_model: String::new(),
                embedding_dim: 1536, chunk_size: 512, chunk_overlap: 64, keyword_only: true, updated_at: String::new(),
            });
            match palace {
                Ok(palace) => {
                    created.push(palace.id.clone());
                    bot.palace_id = Some(palace.id);
                }
                Err(error) => {
                    self.discard_palaces(&created);
                    return Err(error);
                }
            }
        }
        if let Err(error) = self.store.save_group_bots(conversation_id, &bots) {
            self.discard_palaces(&created);
            return Err(error);
        }
        self.store.list_group_bots(conversation_id)
    }

    /// Removes palaces created for a save that then failed; a failed removal is logged, not hidden.
    fn discard_palaces(&self, palaces: &[String]) {
        for palace in palaces {
            if let Err(error) = self.memory.delete_palace(palace) {
                tracing::warn!(code = error.code(), palace_id = %palace, error = %error, "Could not remove a palace created for a failed member save");
            }
        }
    }

    pub fn send_group_message(&self, req: GroupMessageRequest, sink: Arc<dyn EventSink>) -> AppResult<GroupRoundStarted> {
        self.group_chat.start(&self.runner, req, sink)
    }

    pub fn cancel_group_round(&self, round_id: &str) -> bool {
        self.group_chat.cancel(&self.runner, round_id)
    }
}
