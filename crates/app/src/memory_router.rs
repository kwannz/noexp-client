//! Composition-root Memory Palace router (`crates/app`, Section 6.6):
//! - Routes each palace to `EmbeddedSqliteMemoryStore` or `QdrantMemoryStore` by `PalaceConfig.backend`.
//! - Manages external Qdrant API keys exclusively via `PalaceSecretStore`: one 0600 file per palace in the
//!   data directory, never the keychain (ADR-017, the one exception to the single keychain entry),
//!   never writing plaintext keys into SQLite or returning them to frontend shells.
//! - Uses keyword search for every palace.

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use core::context::recall::{sanitize_memory_content, DEFAULT_MEMORY_ROOM};
use kernel::{
    AppError, AppResult, EventSink, RunEvent, MemoryBackendKind, MemoryEntry,
    MemoryRememberedPayload, MemorySearchHit, MemorySource, MemoryStore, PalaceConfig,
};
use net::{QdrantMemoryStore, QdrantPalaceEndpoint};
use store::{EmbeddedSqliteMemoryStore, PalaceSecretStore, SqliteStore};

/// Dual-backend Memory Palace router coordinating `EmbeddedSqliteMemoryStore`, `QdrantMemoryStore`,
/// and `PalaceSecretStore`.
pub struct RoutedMemoryStore {
    store: Arc<SqliteStore>,
    embedded: Arc<EmbeddedSqliteMemoryStore>,
    qdrant: Arc<QdrantMemoryStore>,
    secrets: Arc<PalaceSecretStore>,
}

impl RoutedMemoryStore {
    pub fn open(
        store: Arc<SqliteStore>,
        palaces_dir: impl AsRef<Path>,
        secrets_dir: impl AsRef<Path>,
    ) -> AppResult<Self> {
        let embedded = Arc::new(EmbeddedSqliteMemoryStore::open(palaces_dir)?);
        let secrets = Arc::new(PalaceSecretStore::new(secrets_dir));

        let store_for_resolve = Arc::clone(&store);
        let secrets_for_resolve = Arc::clone(&secrets);
        let resolve_endpoint = Arc::new(move |palace_id: &str| {
            let cfg = store_for_resolve.get_palace(palace_id)?;
            let base_url = cfg
                .external_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::InvalidInput(format!(
                        "Palace '{palace_id}' is configured for Qdrant but has no external_url"
                    ))
                })?
                .to_string();
            let api_key = secrets_for_resolve.get_api_key(palace_id)?;
            Ok(QdrantPalaceEndpoint {
                base_url,
                api_key,
                embedding_dim: cfg.embedding_dim.max(1),
            })
        });

        let store_for_list = Arc::clone(&store);
        let list_palace_ids = Arc::new(move || {
            let palaces = store_for_list.list_palaces()?;
            Ok(palaces
                .into_iter()
                .filter(|p| p.backend == MemoryBackendKind::Qdrant)
                .map(|p| p.id)
                .collect())
        });

        let qdrant = Arc::new(QdrantMemoryStore::new(resolve_endpoint, list_palace_ids)?);
        Ok(Self {
            store,
            embedded,
            qdrant,
            secrets,
        })
    }

    fn backend_for(&self, palace_id: &str) -> AppResult<MemoryBackendKind> {
        match self.store.get_palace(palace_id) {
            Ok(cfg) => Ok(cfg.backend),
            Err(AppError::NotFound(_)) => Ok(MemoryBackendKind::EmbeddedSqlite),
            Err(err) => Err(err),
        }
    }

    fn hydrate_secret_flag(&self, mut cfg: PalaceConfig) -> PalaceConfig {
        cfg.external_api_key = None;
        cfg.has_external_api_key = match self.secrets.get_api_key(&cfg.id) {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(err) => {
                tracing::warn!(
                    code = "MEM-030",
                    palace_id = %cfg.id,
                    error = %err,
                    "Failed to inspect external API key state for palace"
                );
                false
            }
        };
        cfg
    }

    pub fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> {
        let palaces = self.store.list_palaces()?;
        Ok(palaces
            .into_iter()
            .map(|cfg| self.hydrate_secret_flag(cfg))
            .collect())
    }

    pub fn save_palace(&self, palace: &PalaceConfig) -> AppResult<PalaceConfig> {
        let mut sanitized_in = palace.clone();
        let incoming_key = sanitized_in.external_api_key.take();
        let saved = self.store.save_palace(&sanitized_in)?;

        if let Some(raw_key) = incoming_key {
            let trimmed = raw_key.trim();
            if trimmed.is_empty() {
                self.secrets.delete_api_key(&saved.id)?;
            } else {
                self.secrets.set_api_key(&saved.id, trimmed)?;
            }
        }
        Ok(self.hydrate_secret_flag(saved))
    }

    pub fn delete_palace(&self, palace_id: &str) -> AppResult<bool> {
        let deleted = self.store.delete_palace(palace_id)?;
        if let Err(err) = self.embedded.remove_palace_db(palace_id) {
            tracing::warn!(
                code = "MEM-031",
                palace_id = %palace_id,
                error = %err,
                "Failed to remove physical SQLite database file for deleted palace"
            );
        }
        if let Err(err) = self.secrets.delete_api_key(palace_id) {
            tracing::warn!(
                code = "MEM-032",
                palace_id = %palace_id,
                error = %err,
                "Failed to remove stored API key for deleted palace"
            );
        }
        Ok(deleted)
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
        let cfg = self.store.get_palace(palace_id)?;
        let sanitized = sanitize_memory_content(content);
        if sanitized.is_empty() {
            return Err(AppError::InvalidInput(
                "Memory content cannot be empty".to_string(),
            ));
        }
        let clean_room = if room.trim().is_empty() {
            DEFAULT_MEMORY_ROOM.to_string()
        } else {
            room.trim().to_string()
        };

        let entry = MemoryEntry {
            id: Uuid::new_v4().to_string(),
            palace_id: cfg.id.clone(),
            room: clean_room,
            content: sanitized,
            source,
            conversation_id,
            message_id,
            created_at: Utc::now().to_rfc3339(),
        };
        let saved = self.save(&entry, None).await?;
        sink.emit(RunEvent::MemoryRemembered(MemoryRememberedPayload {
            conversation_id: saved.conversation_id.clone().unwrap_or_else(String::new),
            entry: saved.clone(),
        }));
        Ok(saved)
    }

    pub async fn import_palace(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let cfg = self.store.get_palace(palace_id)?;
        if entries.is_empty() {
            return Ok(0);
        }
        let mut normalized: Vec<MemoryEntry> = Vec::with_capacity(entries.len());
        for raw in entries {
            let clean = sanitize_memory_content(&raw.content);
            if clean.is_empty() {
                continue;
            }
            let mut item = raw.clone();
            if item.id.trim().is_empty() {
                item.id = Uuid::new_v4().to_string();
            }
            item.palace_id = cfg.id.clone();
            if item.room.trim().is_empty() {
                item.room = DEFAULT_MEMORY_ROOM.to_string();
            }
            item.content = clean;
            if item.created_at.trim().is_empty() {
                item.created_at = Utc::now().to_rfc3339();
            }
            normalized.push(item);
        }
        if normalized.is_empty() {
            return Ok(0);
        }

        self.import_entries(&cfg.id, &normalized).await
    }

    pub async fn rebuild_palace_index(&self, palace_id: &str) -> AppResult<usize> {
        let cfg = self.store.get_palace(palace_id)?;
        self.rebuild_index(&cfg.id).await
    }
}

use std::future::Future;
use std::pin::Pin;

impl MemoryStore for RoutedMemoryStore {
    fn save<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        entry: &'life1 MemoryEntry,
        embedding: Option<&'life2 [f32]>,
    ) -> Pin<Box<dyn Future<Output = AppResult<MemoryEntry>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(&entry.palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => self.embedded.save(entry, embedding).await,
                MemoryBackendKind::Qdrant => self.qdrant.save(entry, embedding).await,
            }
        })
    }

    fn search<'life0, 'life1, 'life2, 'life3, 'life4, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
        query: &'life2 str,
        query_vec: Option<&'life3 [f32]>,
        room: Option<&'life4 str>,
        limit: usize,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemorySearchHit>>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        'life4: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => {
                    self.embedded
                        .search(palace_id, query, query_vec, room, limit)
                        .await
                }
                MemoryBackendKind::Qdrant => {
                    self.qdrant
                        .search(palace_id, query, query_vec, room, limit)
                        .await
                }
            }
        })
    }

    fn list<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
        room: Option<&'life2 str>,
        query: Option<&'life3 str>,
        limit: usize,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemoryEntry>>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => {
                    self.embedded.list(palace_id, room, query, limit).await
                }
                MemoryBackendKind::Qdrant => self.qdrant.list(palace_id, room, query, limit).await,
            }
        })
    }

    fn delete<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
        entry_id: &'life2 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<bool>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => self.embedded.delete(palace_id, entry_id).await,
                MemoryBackendKind::Qdrant => self.qdrant.delete(palace_id, entry_id).await,
            }
        })
    }

    fn delete_auto_for_conversation<'life0, 'life1, 'async_trait>(
        &'life0 self,
        conversation_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut total = self
                .embedded
                .delete_auto_for_conversation(conversation_id)
                .await?;
            let has_qdrant = self
                .store
                .list_palaces()
                .map(|list| list.iter().any(|p| p.backend == MemoryBackendKind::Qdrant))
                .unwrap_or(false);
            if has_qdrant {
                match self
                    .qdrant
                    .delete_auto_for_conversation(conversation_id)
                    .await
                {
                    Ok(n) => total = total.saturating_add(n),
                    Err(err) => {
                        tracing::warn!(
                            code = "MEM-033",
                            conversation_id = %conversation_id,
                            error = %err,
                            "Failed to cascade AutoDistill deletion on external Qdrant backend"
                        );
                    }
                }
            }
            Ok(total)
        })
    }

    fn export_entries<'life0, 'life1, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemoryEntry>>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => self.embedded.export_entries(palace_id).await,
                MemoryBackendKind::Qdrant => self.qdrant.export_entries(palace_id).await,
            }
        })
    }

    fn import_entries<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
        entries: &'life2 [MemoryEntry],
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => {
                    self.embedded.import_entries(palace_id, entries).await
                }
                MemoryBackendKind::Qdrant => self.qdrant.import_entries(palace_id, entries).await,
            }
        })
    }

    fn rebuild_index<'life0, 'life1, 'async_trait>(
        &'life0 self,
        palace_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.backend_for(palace_id)? {
                MemoryBackendKind::EmbeddedSqlite => self.embedded.rebuild_index(palace_id).await,
                MemoryBackendKind::Qdrant => self.qdrant.rebuild_index(palace_id).await,
            }
        })
    }
}
