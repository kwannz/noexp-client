//! 职责：记忆宫殿与会话能力授权相关的 `AppContext` 便捷方法（`dispatch_memory.rs`）。
//! 边界与依赖：归属 `crates/app`，委托 `RoutedMemoryStore` 与 `store::SqliteStore`。
//! 核心不变量/约束：列表查询默认上限裁剪至 `[1, 2000]`。

use kernel::{
    AppResult, CapabilityKind, ConversationCapability, ConversationPalaceMount, EventSink,
    MemoryEntry, MemorySource, MemoryStore, PalaceConfig,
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

    pub async fn list_memories(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<MemoryEntry>> {
        self.memory
            .list(
                palace_id,
                room,
                query,
                limit.unwrap_or(200).clamp(1, 2000) as usize,
            )
            .await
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
