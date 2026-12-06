//! 职责：管理记忆宫殿（`palaces`）、对话宫殿挂载（`conversation_palace_mounts`）、站点授权（`conversation_site_permissions`）、对话能力开关（`conversation_capabilities`）与浏览器控制态持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo` 与 `kernel` 对应契约类型。
//! 核心不变量/约束：不在 SQLite 中存储外部宫殿 API Key；站点 origin 统一标准化为小写非空字符串。

use kernel::{
    AppError, AppResult, BrowserControlState, CapabilityKind, Conversation, ConversationCapability,
    ConversationPalaceMount, MemoryBackendKind, PalaceConfig, SitePermission,
};
use rusqlite::{params, Row};

use crate::repo::{
    exec_bool, exists_by_id, id_or_new, now_iso, opt_trimmed, query_vec, require_non_empty,
    str_enum, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const PALACE_REPO: SqliteRepo<PalaceConfig> = SqliteRepo {
    table: "palaces",
    pk: "id",
    cols: "id, name, backend, external_url, chunk_size, chunk_overlap, updated_at",
    order_by: "updated_at DESC, name ASC",
    label: "Palace",
    map: map_palace,
};

str_enum!(backend_str, parse_backend, MemoryBackendKind, default = MemoryBackendKind::EmbeddedSqlite;
    MemoryBackendKind::EmbeddedSqlite => "embedded_sqlite" => MemoryBackendKind::EmbeddedSqlite,
    MemoryBackendKind::Qdrant => "qdrant" => MemoryBackendKind::Qdrant,
);

str_enum!(control_state_to_str, parse_control_state, BrowserControlState, default = BrowserControlState::Idle;
    BrowserControlState::Idle => "idle" => BrowserControlState::Idle,
    BrowserControlState::Agent => "agent" => BrowserControlState::Agent,
    BrowserControlState::HandedOff => "handed_off" => BrowserControlState::HandedOff,
    BrowserControlState::User => "user" => BrowserControlState::User,
);

fn cap_str(cap: CapabilityKind) -> &'static str {
    match cap {
        CapabilityKind::Browser => "browser",
        CapabilityKind::Ssh => "ssh",
        CapabilityKind::Computer => "computer",
    }
}

fn parse_cap(raw: &str) -> AppResult<CapabilityKind> {
    match raw {
        "browser" => Ok(CapabilityKind::Browser),
        "ssh" => Ok(CapabilityKind::Ssh),
        "computer" => Ok(CapabilityKind::Computer),
        other => Err(AppError::Storage(format!("Unknown capability: {other}"))),
    }
}

fn map_palace(row: &Row<'_>) -> AppResult<PalaceConfig> {
    Ok(PalaceConfig {
        id: row.col(0)?,
        name: row.col(1)?,
        backend: parse_backend(&row.col::<String>(2)?),
        external_url: row.col(3)?,
        external_api_key: None,
        has_external_api_key: false,
        chunk_size: row.col::<i64>(4)?.max(64) as u32,
        chunk_overlap: row.u32_col(5)?,
        updated_at: row.col(6)?,
    })
}

impl SqliteStore {
    pub fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> {
        self.with_read(|c| PALACE_REPO.list(c))
    }

    pub fn get_palace(&self, palace_id: &str) -> AppResult<PalaceConfig> {
        self.with_read(|c| PALACE_REPO.get(c, palace_id))
    }

    pub fn save_palace(&self, palace: &PalaceConfig) -> AppResult<PalaceConfig> {
        let name = require_non_empty(&palace.name, "Palace name cannot be empty")?;
        if !palace.id.is_empty() {
            kernel::text::validate_palace_id(&palace.id)?;
        }
        let saved = PalaceConfig {
            id: id_or_new(&palace.id, ""),
            name: name.to_string(),
            backend: palace.backend,
            external_url: opt_trimmed(palace.external_url.as_deref()).map(str::to_owned),
            external_api_key: None,
            has_external_api_key: palace.has_external_api_key,
            chunk_size: palace.chunk_size.max(64),
            chunk_overlap: palace.chunk_overlap,
            updated_at: now_iso(),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO palaces (id, name, backend, external_url, chunk_size, chunk_overlap, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name, backend=excluded.backend,
                     external_url=excluded.external_url, chunk_size=excluded.chunk_size,
                     chunk_overlap=excluded.chunk_overlap, updated_at=excluded.updated_at",
                params![
                    saved.id, saved.name, backend_str(saved.backend), saved.external_url,
                    i64::from(saved.chunk_size), i64::from(saved.chunk_overlap), saved.updated_at,
                ],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn delete_palace(&self, palace_id: &str) -> AppResult<bool> {
        self.with_conn(|c| PALACE_REPO.delete(c, palace_id))
    }

    pub fn is_palace_mounted(&self, palace_id: &str) -> AppResult<bool> {
        self.with_read(|c| {
            let count: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM conversation_palace_mounts WHERE palace_id = ?1",
                    params![palace_id],
                    |r| r.get(0),
                )
                .db()?;
            Ok(count > 0)
        })
    }

    pub fn list_conversation_palaces(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT conversation_id, palace_id, mounted_at FROM conversation_palace_mounts WHERE conversation_id = ?1 ORDER BY mounted_at ASC",
                params![conversation_id],
                |r| Ok(ConversationPalaceMount { conversation_id: r.col(0)?, palace_id: r.col(1)?, mounted_at: r.col(2)? }),
            )
        })
    }

    pub fn set_conversation_palaces(
        &self,
        conversation_id: &str,
        palace_ids: &[String],
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        let conv = require_non_empty(conversation_id, "conversationId cannot be empty")?;
        let now = now_iso();
        self.in_tx(|tx| {
            if !exists_by_id(tx, "conversations", "id", conv)? {
                return Err(AppError::NotFound(format!("Conversation not found: {conv}")));
            }
            let mut unique_ids = Vec::new();
            for raw in palace_ids {
                let pid = raw.trim();
                if pid.is_empty() || unique_ids.iter().any(|x| x == pid) {
                    continue;
                }
                if !exists_by_id(tx, "palaces", "id", pid)? {
                    return Err(AppError::NotFound(format!("Palace not found: {pid}")));
                }
                unique_ids.push(pid.to_string());
            }
            tx.execute("DELETE FROM conversation_palace_mounts WHERE conversation_id = ?1", params![conv]).db()?;
            let mut out = Vec::with_capacity(unique_ids.len());
            for pid in unique_ids {
                tx.execute(
                    "INSERT INTO conversation_palace_mounts (conversation_id, palace_id, mounted_at) VALUES (?1, ?2, ?3)",
                    params![conv, pid, now],
                )
                .db()?;
                out.push(ConversationPalaceMount { conversation_id: conv.to_string(), palace_id: pid, mounted_at: now.clone() });
            }
            Ok(out)
        })
    }

    pub fn list_site_permissions(&self, conversation_id: &str) -> AppResult<Vec<SitePermission>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT conversation_id, origin, granted_at FROM conversation_site_permissions WHERE conversation_id = ?1 ORDER BY granted_at ASC",
                params![conversation_id],
                |r| Ok(SitePermission { conversation_id: r.col(0)?, origin: r.col(1)?, granted_at: r.col(2)? }),
            )
        })
    }

    pub fn grant_site_permission(
        &self,
        conversation_id: &str,
        origin: &str,
    ) -> AppResult<SitePermission> {
        let clean = require_non_empty(origin, "Origin cannot be empty")?.to_ascii_lowercase();
        let now = now_iso();
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO conversation_site_permissions (conversation_id, origin, granted_at) VALUES (?1, ?2, ?3)",
                params![conversation_id, clean, now],
            )
            .db()?;
            Ok(SitePermission { conversation_id: conversation_id.to_string(), origin: clean, granted_at: now })
        })
    }

    pub fn revoke_site_permission(&self, conversation_id: &str, origin: &str) -> AppResult<bool> {
        let clean = origin.trim().to_ascii_lowercase();
        self.with_conn(|c| {
            exec_bool(c, "DELETE FROM conversation_site_permissions WHERE conversation_id = ?1 AND origin = ?2", params![conversation_id, clean])
        })
    }

    pub fn list_conversation_capabilities(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationCapability>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT conversation_id, capability, granted_at FROM conversation_capabilities WHERE conversation_id = ?1 ORDER BY granted_at ASC",
                params![conversation_id],
                |r| Ok(ConversationCapability {
                    conversation_id: r.col(0)?,
                    capability: parse_cap(&r.col::<String>(1)?)?,
                    granted_at: r.col(2)?,
                }),
            )
        })
    }

    pub fn grant_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<ConversationCapability> {
        let now = now_iso();
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO conversation_capabilities (conversation_id, capability, granted_at) VALUES (?1, ?2, ?3)",
                params![conversation_id, cap_str(capability), now],
            )
            .db()?;
            Ok(ConversationCapability { conversation_id: conversation_id.to_string(), capability, granted_at: now })
        })
    }

    pub fn revoke_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<bool> {
        self.with_conn(|c| {
            exec_bool(c, "DELETE FROM conversation_capabilities WHERE conversation_id = ?1 AND capability = ?2", params![conversation_id, cap_str(capability)])
        })
    }

    pub fn update_conversation_browser_state(
        &self,
        conversation_id: &str,
        profile_id: Option<Option<&str>>,
        state: Option<BrowserControlState>,
        space_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        self.with_conn(|c| {
            c.execute(
                "UPDATE conversations SET
                 browser_profile_id = CASE WHEN ?1 THEN ?2 ELSE browser_profile_id END,
                 browser_control_state = COALESCE(?3, browser_control_state),
                 browser_space_id = CASE WHEN ?4 THEN ?5 ELSE browser_space_id END,
                 updated_at = ?6 WHERE id = ?7",
                params![
                    profile_id.is_some(),
                    opt_trimmed(profile_id.flatten()),
                    state.map(control_state_to_str),
                    space_id.is_some(),
                    opt_trimmed(space_id.flatten()),
                    now_iso(),
                    conversation_id,
                ],
            )
            .db()
            .map(|_| ())
        })?;
        self.get_conversation(conversation_id)
    }

    pub fn rebind_after_browser_space_release(
        &self,
        conversation_id: &str,
        released: &str,
        replacement: Option<&str>,
    ) -> AppResult<()> {
        self.with_conn(|c| {
            c.execute(
                "UPDATE conversations SET browser_space_id = ?1, browser_control_state = 'idle', updated_at = ?2 WHERE id = ?3 AND browser_space_id = ?4",
                params![replacement, now_iso(), conversation_id, released],
            )
            .db()
            .map(|_| ())
        })
    }
}
