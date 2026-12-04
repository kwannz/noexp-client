//! 职责：组合根双后端记忆宫殿路由器（`EmbeddedSqliteMemoryStore` 与 `QdrantMemoryStore` + `PalaceSecretStore`）。
//! 边界与依赖：归属 `crates/app`，实现 `kernel::MemoryStore`，外部 Qdrant API Key 仅存 `0600` 独立宫殿密钥文件（ADR-017）。
//! 核心不变量/约束：明文宫殿密钥永不入 SQLite 或返回前端；删除宫殿同步清理本地库与密钥文件。

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use chrono::Utc;
use core::context::recall::{sanitize_memory_content, DEFAULT_MEMORY_ROOM};
use kernel::{
    AppError, AppResult, EventSink, MemoryBackendKind, MemoryEntry, MemoryRememberedPayload,
    MemorySearchHit, MemorySource, MemoryStore, PalaceConfig, RunEvent,
};
use net::{QdrantMemoryStore, QdrantPalaceEndpoint};
use store::{EmbeddedSqliteMemoryStore, PalaceSecretStore, SqliteStore};
use uuid::Uuid;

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
            Ok(QdrantPalaceEndpoint {
                base_url,
                api_key: secrets_for_resolve.get_api_key(palace_id)?,
            })
        });
        let store_for_list = Arc::clone(&store);
        let list_palace_ids = Arc::new(move || {
            Ok(store_for_list
                .list_palaces()?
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
                tracing::warn!(code = "MEM-030", palace_id = %cfg.id, error = %err, "Failed to inspect external API key state for palace");
                false
            }
        };
        cfg
    }

    pub fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> {
        Ok(self
            .store
            .list_palaces()?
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
            tracing::warn!(code = "MEM-031", palace_id = %palace_id, error = %err, "Failed to remove physical SQLite database file for deleted palace");
        }
        if let Err(err) = self.secrets.delete_api_key(palace_id) {
            tracing::warn!(code = "MEM-032", palace_id = %palace_id, error = %err, "Failed to remove stored API key for deleted palace");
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
        let saved = self
            .save(&MemoryEntry {
                id: Uuid::new_v4().to_string(),
                palace_id: cfg.id,
                room: clean_room,
                content: sanitized,
                source,
                conversation_id,
                message_id,
                created_at: Utc::now().to_rfc3339(),
            })
            .await?;
        sink.emit(RunEvent::MemoryRemembered(MemoryRememberedPayload {
            conversation_id: saved.conversation_id.clone().unwrap_or_else(String::new),
            entry: saved.clone(),
        }));
        Ok(saved)
    }

    pub async fn import_palace(
        &self,
        palace_id: &str,
        entries: &[MemoryEntry],
    ) -> AppResult<usize> {
        let cfg = self.store.get_palace(palace_id)?;
        if entries.is_empty() {
            return Ok(0);
        }
        let mut normalized = Vec::with_capacity(entries.len());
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

macro_rules! route_palace {
    ($self:ident, $pid:expr, $method:ident ( $($arg:expr),* )) => {
        Box::pin(async move {
            match $self.backend_for($pid)? {
                MemoryBackendKind::EmbeddedSqlite => $self.embedded.$method($($arg),*).await,
                MemoryBackendKind::Qdrant => $self.qdrant.$method($($arg),*).await,
            }
        })
    };
}

impl MemoryStore for RoutedMemoryStore {
    fn save<'a, 'b, 't>(
        &'a self,
        entry: &'b MemoryEntry,
    ) -> Pin<Box<dyn Future<Output = AppResult<MemoryEntry>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        Self: 't,
    {
        route_palace!(self, &entry.palace_id, save(entry))
    }

    fn search<'a, 'b, 'c, 'd, 't>(
        &'a self,
        palace_id: &'b str,
        query: &'c str,
        room: Option<&'d str>,
        limit: usize,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemorySearchHit>>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        'c: 't,
        'd: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, search(palace_id, query, room, limit))
    }

    fn list<'a, 'b, 'c, 'd, 't>(
        &'a self,
        palace_id: &'b str,
        room: Option<&'c str>,
        query: Option<&'d str>,
        limit: usize,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemoryEntry>>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        'c: 't,
        'd: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, list(palace_id, room, query, limit))
    }

    fn delete<'a, 'b, 'c, 't>(
        &'a self,
        palace_id: &'b str,
        entry_id: &'c str,
    ) -> Pin<Box<dyn Future<Output = AppResult<bool>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        'c: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, delete(palace_id, entry_id))
    }

    fn delete_auto_for_conversation<'a, 'b, 't>(
        &'a self,
        conversation_id: &'b str,
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        Self: 't,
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
                        tracing::warn!(code = "MEM-033", conversation_id = %conversation_id, error = %err, "Failed to cascade AutoDistill deletion on external Qdrant backend")
                    }
                }
            }
            Ok(total)
        })
    }

    fn export_entries<'a, 'b, 't>(
        &'a self,
        palace_id: &'b str,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<MemoryEntry>>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, export_entries(palace_id))
    }

    fn import_entries<'a, 'b, 'c, 't>(
        &'a self,
        palace_id: &'b str,
        entries: &'c [MemoryEntry],
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        'c: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, import_entries(palace_id, entries))
    }

    fn rebuild_index<'a, 'b, 't>(
        &'a self,
        palace_id: &'b str,
    ) -> Pin<Box<dyn Future<Output = AppResult<usize>> + Send + 't>>
    where
        'a: 't,
        'b: 't,
        Self: 't,
    {
        route_palace!(self, palace_id, rebuild_index(palace_id))
    }
}
