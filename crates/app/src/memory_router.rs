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

type BoxFut<'t, T> = Pin<Box<dyn Future<Output = AppResult<T>> + Send + 't>>;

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
        let (s_res, sec_res, s_list) =
            (Arc::clone(&store), Arc::clone(&secrets), Arc::clone(&store));
        let resolve_endpoint = Arc::new(move |palace_id: &str| {
            let cfg = s_res.get_palace(palace_id)?;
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
                api_key: sec_res.get_api_key(palace_id)?,
            })
        });
        let list_palace_ids = Arc::new(move || {
            Ok(s_list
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
            Ok(opt) => opt.is_some(),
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
                "Memory content cannot be empty".into(),
            ));
        }
        let room_name = if room.trim().is_empty() {
            DEFAULT_MEMORY_ROOM
        } else {
            room.trim()
        };
        let saved = self
            .save(&MemoryEntry {
                id: Uuid::new_v4().to_string(),
                palace_id: cfg.id,
                room: room_name.to_string(),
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
        let normalized: Vec<MemoryEntry> = entries
            .iter()
            .filter_map(|raw| {
                let clean = sanitize_memory_content(&raw.content);
                (!clean.is_empty()).then(|| MemoryEntry {
                    id: if raw.id.trim().is_empty() {
                        Uuid::new_v4().to_string()
                    } else {
                        raw.id.clone()
                    },
                    palace_id: cfg.id.clone(),
                    room: if raw.room.trim().is_empty() {
                        DEFAULT_MEMORY_ROOM.into()
                    } else {
                        raw.room.clone()
                    },
                    content: clean,
                    created_at: if raw.created_at.trim().is_empty() {
                        Utc::now().to_rfc3339()
                    } else {
                        raw.created_at.clone()
                    },
                    ..raw.clone()
                })
            })
            .collect();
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

macro_rules! routed_fn {
    ($name:ident < $($lt:lifetime),+ > ( &$s_lt:lifetime $self:ident $(, $arg:ident : $ty:ty)* ) -> $ret:ty => $pid:expr ; $($call_arg:expr),* ) => {
        fn $name<$($lt,)+ 't>(&$s_lt $self $(, $arg : $ty)*) -> BoxFut<'t, $ret>
        where $($lt: 't,)+ Self: 't {
            Box::pin(async move {
                match $self.backend_for($pid)? {
                    MemoryBackendKind::EmbeddedSqlite => $self.embedded.$name($($call_arg),*).await,
                    MemoryBackendKind::Qdrant => $self.qdrant.$name($($call_arg),*).await,
                }
            })
        }
    };
}

impl MemoryStore for RoutedMemoryStore {
    routed_fn!(save<'a, 'b>(&'a self, entry: &'b MemoryEntry) -> MemoryEntry => &entry.palace_id; entry);
    routed_fn!(search<'a, 'b, 'c, 'd>(&'a self, pid: &'b str, q: &'c str, r: Option<&'d str>, lim: usize) -> Vec<MemorySearchHit> => pid; pid, q, r, lim);
    routed_fn!(list<'a, 'b, 'c, 'd>(&'a self, pid: &'b str, r: Option<&'c str>, q: Option<&'d str>, lim: usize) -> Vec<MemoryEntry> => pid; pid, r, q, lim);
    routed_fn!(delete<'a, 'b, 'c>(&'a self, pid: &'b str, eid: &'c str) -> bool => pid; pid, eid);
    routed_fn!(export_entries<'a, 'b>(&'a self, pid: &'b str) -> Vec<MemoryEntry> => pid; pid);
    routed_fn!(import_entries<'a, 'b, 'c>(&'a self, pid: &'b str, entries: &'c [MemoryEntry]) -> usize => pid; pid, entries);
    routed_fn!(rebuild_index<'a, 'b>(&'a self, pid: &'b str) -> usize => pid; pid);

    fn delete_auto_for_conversation<'a, 'b, 't>(&'a self, conv_id: &'b str) -> BoxFut<'t, usize>
    where
        'a: 't,
        'b: 't,
        Self: 't,
    {
        Box::pin(async move {
            let mut total = self.embedded.delete_auto_for_conversation(conv_id).await?;
            if self
                .store
                .list_palaces()
                .is_ok_and(|l| l.iter().any(|p| p.backend == MemoryBackendKind::Qdrant))
            {
                match self.qdrant.delete_auto_for_conversation(conv_id).await {
                    Ok(n) => total = total.saturating_add(n),
                    Err(err) => {
                        tracing::warn!(code = "MEM-033", conversation_id = %conv_id, error = %err, "Failed to cascade AutoDistill deletion on external Qdrant backend")
                    }
                }
            }
            Ok(total)
        })
    }
}
