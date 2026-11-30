//! Stage 5 `AppContext` command handlers (Memory Palace, Browser Profiles/Cancel/Site Permissions,
//! and Conversation Capabilities) extracted from `dispatch.rs` to keep every file well under 1,000 lines.

use kernel::{
    AppResult, BrowserProfileInfo, CapabilityKind, ConversationCapability, ConversationPalaceMount,
    EventSink, MemoryEntry, MemorySource, MemoryStore, PalaceConfig, SitePermission,
};

use crate::wiring::AppContext;

impl AppContext {
    pub fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> {
        self.memory.list_palaces()
    }

    pub fn save_palace(&self, palace: &PalaceConfig) -> AppResult<PalaceConfig> {
        self.memory.save_palace(palace)
    }

    pub fn delete_palace(&self, palace_id: &str) -> AppResult<bool> {
        self.memory.delete_palace(palace_id)
    }

    pub fn mount_palaces(
        &self,
        conversation_id: &str,
        palace_ids: &[String],
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        self.store
            .set_conversation_palaces(conversation_id, palace_ids)
    }

    pub fn list_mounted_palaces(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        self.store.list_conversation_palaces(conversation_id)
    }

    pub async fn list_memories(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<MemoryEntry>> {
        let cap = limit.unwrap_or(200).clamp(1, 2000) as usize;
        self.memory.list(palace_id, room, query, cap).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn remember_entry(
        &self,
        palace_id: &str,
        room: &str,
        content: &str,
        conversation_id: Option<String>,
        message_id: Option<String>,
        source: MemorySource,
        sink: &dyn EventSink,
    ) -> AppResult<MemoryEntry> {
        self.memory
            .remember_entry(
                palace_id,
                room,
                content,
                conversation_id,
                message_id,
                source,
                sink,
            )
            .await
    }

    pub async fn delete_memory(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        self.memory.delete(palace_id, entry_id).await
    }

    pub async fn export_palace(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> {
        self.memory.export_entries(palace_id).await
    }

    pub async fn import_palace(
        &self,
        palace_id: &str,
        entries: &[MemoryEntry],
    ) -> AppResult<usize> {
        self.memory.import_palace(palace_id, entries).await
    }

    pub async fn rebuild_palace_index(&self, palace_id: &str) -> AppResult<usize> {
        self.memory.rebuild_palace_index(palace_id).await
    }

    pub async fn list_browser_profiles(&self) -> AppResult<Vec<BrowserProfileInfo>> {
        self.browser.list_profiles().await
    }

    pub async fn cancel_browser_exec(&self, space_id: &str) -> AppResult<bool> {
        self.browser.cancel_active(space_id).await
    }

    pub fn list_site_permissions(&self, conversation_id: &str) -> AppResult<Vec<SitePermission>> {
        self.store.list_site_permissions(conversation_id)
    }

    pub fn revoke_site_permission(&self, conversation_id: &str, origin: &str) -> AppResult<bool> {
        self.store.revoke_site_permission(conversation_id, origin)
    }

    pub fn list_conversation_capabilities(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationCapability>> {
        self.store.list_conversation_capabilities(conversation_id)
    }

    pub fn revoke_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<bool> {
        self.store
            .revoke_conversation_capability(conversation_id, capability)
    }
}
