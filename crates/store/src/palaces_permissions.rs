use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, BrowserControlState, CapabilityKind, Conversation,
    ConversationCapability, ConversationPalaceMount, MemoryBackendKind, PalaceConfig,
    SitePermission,
};

fn backend_to_str(kind: MemoryBackendKind) -> &'static str {
    match kind {
        MemoryBackendKind::EmbeddedSqlite => "embedded_sqlite",
        MemoryBackendKind::Qdrant => "qdrant",
    }
}

fn parse_backend(raw: &str) -> MemoryBackendKind {
    match raw {
        "qdrant" => MemoryBackendKind::Qdrant,
        _ => MemoryBackendKind::EmbeddedSqlite,
    }
}

fn cap_to_str(cap: CapabilityKind) -> &'static str {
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

pub(crate) fn control_state_to_str(state: BrowserControlState) -> &'static str {
    match state {
        BrowserControlState::Idle => "idle",
        BrowserControlState::Agent => "agent",
        BrowserControlState::HandedOff => "handed_off",
        BrowserControlState::User => "user",
    }
}

pub(crate) fn parse_control_state(raw: &str) -> BrowserControlState {
    match raw {
        "agent" => BrowserControlState::Agent,
        "handed_off" => BrowserControlState::HandedOff,
        "user" => BrowserControlState::User,
        _ => BrowserControlState::Idle,
    }
}

fn row_to_palace(row: &Row<'_>) -> rusqlite::Result<PalaceConfig> {
    let backend_raw: String = row.get(2)?;
    let dim: i64 = row.get(5)?;
    let chunk_size: i64 = row.get(6)?;
    let chunk_overlap: i64 = row.get(7)?;
    let keyword_only: i64 = row.get(8)?;
    Ok(PalaceConfig {
        id: row.get(0)?,
        name: row.get(1)?,
        backend: parse_backend(&backend_raw),
        external_url: row.get(3)?,
        external_api_key: None,
        has_external_api_key: false,
        embedding_model: row.get(4)?,
        embedding_dim: dim.max(0) as u32,
        chunk_size: chunk_size.max(64) as u32,
        chunk_overlap: chunk_overlap.max(0) as u32,
        keyword_only: keyword_only != 0,
        updated_at: row.get(9)?,
    })
}

impl SqliteStore {
    pub fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, backend, external_url, embedding_model, embedding_dim,
                        chunk_size, chunk_overlap, keyword_only, updated_at
                 FROM palaces ORDER BY updated_at DESC, name ASC",
            )
            .db()?;
        let rows = stmt.query_map([], row_to_palace).db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn get_palace(&self, palace_id: &str) -> AppResult<PalaceConfig> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, name, backend, external_url, embedding_model, embedding_dim,
                    chunk_size, chunk_overlap, keyword_only, updated_at
             FROM palaces WHERE id = ?1",
            params![palace_id],
            row_to_palace,
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Palace not found: {palace_id}")))
    }

    pub fn save_palace(&self, palace: &PalaceConfig) -> AppResult<PalaceConfig> {
        let name = palace.name.trim();
        if name.is_empty() {
            return Err(AppError::InvalidInput(
                "Palace name cannot be empty".to_string(),
            ));
        }
        if !palace.keyword_only {
            return Err(AppError::InvalidInput("NOEXP memory uses keyword search. Save the palace in keyword mode.".into()));
        }
        let id = if palace.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            palace.id.trim().to_string()
        };
        let saved = PalaceConfig {
            id,
            name: name.to_string(),
            backend: palace.backend,
            external_url: palace
                .external_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            external_api_key: None,
            has_external_api_key: palace.has_external_api_key,
            embedding_model: String::new(),
            embedding_dim: if palace.embedding_dim == 0 {
                1536
            } else {
                palace.embedding_dim
            },
            chunk_size: palace.chunk_size.max(64),
            chunk_overlap: palace.chunk_overlap,
            keyword_only: palace.keyword_only,
            updated_at: Utc::now().to_rfc3339(),
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO palaces (
                id, name, backend, external_url, embedding_model, embedding_dim,
                chunk_size, chunk_overlap, keyword_only, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, backend=excluded.backend,
                 external_url=excluded.external_url, embedding_dim=excluded.embedding_dim,
                 chunk_size=excluded.chunk_size, chunk_overlap=excluded.chunk_overlap,
                 keyword_only=excluded.keyword_only, updated_at=excluded.updated_at",
            params![
                saved.id,
                saved.name,
                backend_to_str(saved.backend),
                saved.external_url,
                saved.embedding_model,
                i64::from(saved.embedding_dim),
                i64::from(saved.chunk_size),
                i64::from(saved.chunk_overlap),
                if saved.keyword_only { 1_i64 } else { 0_i64 },
                saved.updated_at,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn delete_palace(&self, palace_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM palaces WHERE id = ?1", params![palace_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn list_conversation_palaces(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT conversation_id, palace_id, mounted_at
                 FROM conversation_palace_mounts
                 WHERE conversation_id = ?1
                 ORDER BY mounted_at ASC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok(ConversationPalaceMount {
                    conversation_id: row.get(0)?,
                    palace_id: row.get(1)?,
                    mounted_at: row.get(2)?,
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn set_conversation_palaces(
        &self,
        conversation_id: &str,
        palace_ids: &[String],
    ) -> AppResult<Vec<ConversationPalaceMount>> {
        let conv_trimmed = conversation_id.trim();
        if conv_trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "conversationId cannot be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let conv_exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM conversations WHERE id = ?1",
                params![conv_trimmed],
                |row| row.get(0),
            )
            .optional()
            .db()?;
        if conv_exists.is_none() {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conv_trimmed}"
            )));
        }
        let mut unique_ids: Vec<String> = Vec::new();
        for raw in palace_ids {
            let pid = raw.trim();
            if pid.is_empty() || unique_ids.iter().any(|existing| existing == pid) {
                continue;
            }
            let palace_exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM palaces WHERE id = ?1",
                    params![pid],
                    |row| row.get(0),
                )
                .optional()
                .db()?;
            if palace_exists.is_none() {
                return Err(AppError::NotFound(format!("Palace not found: {pid}")));
            }
            unique_ids.push(pid.to_string());
        }
        tx.execute(
            "DELETE FROM conversation_palace_mounts WHERE conversation_id = ?1",
            params![conv_trimmed],
        )
        .db()?;
        let mut out = Vec::new();
        for pid in unique_ids {
            tx.execute(
                "INSERT INTO conversation_palace_mounts (conversation_id, palace_id, mounted_at)
                 VALUES (?1, ?2, ?3)",
                params![conv_trimmed, pid, now],
            )
            .db()?;
            out.push(ConversationPalaceMount {
                conversation_id: conv_trimmed.to_string(),
                palace_id: pid,
                mounted_at: now.clone(),
            });
        }
        tx.commit().db()?;
        Ok(out)
    }

    pub fn list_site_permissions(&self, conversation_id: &str) -> AppResult<Vec<SitePermission>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT conversation_id, origin, granted_at
                 FROM conversation_site_permissions
                 WHERE conversation_id = ?1
                 ORDER BY granted_at ASC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok(SitePermission {
                    conversation_id: row.get(0)?,
                    origin: row.get(1)?,
                    granted_at: row.get(2)?,
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn grant_site_permission(
        &self,
        conversation_id: &str,
        origin: &str,
    ) -> AppResult<SitePermission> {
        let clean = origin.trim().to_ascii_lowercase();
        if clean.is_empty() {
            return Err(AppError::InvalidInput("Origin cannot be empty".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO conversation_site_permissions (conversation_id, origin, granted_at)
             VALUES (?1, ?2, ?3)",
            params![conversation_id, clean, now],
        )
        .db()?;
        Ok(SitePermission {
            conversation_id: conversation_id.to_string(),
            origin: clean,
            granted_at: now,
        })
    }

    pub fn revoke_site_permission(&self, conversation_id: &str, origin: &str) -> AppResult<bool> {
        let clean = origin.trim().to_ascii_lowercase();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM conversation_site_permissions WHERE conversation_id = ?1 AND origin = ?2",
                params![conversation_id, clean],
            )
            .db()?;
        Ok(affected > 0)
    }

    pub fn list_conversation_capabilities(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationCapability>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT conversation_id, capability, granted_at
                 FROM conversation_capabilities
                 WHERE conversation_id = ?1
                 ORDER BY granted_at ASC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let (cid, raw_cap, granted_at) = row.db()?;
            out.push(ConversationCapability {
                conversation_id: cid,
                capability: parse_cap(&raw_cap)?,
                granted_at,
            });
        }
        Ok(out)
    }

    pub fn grant_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<ConversationCapability> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO conversation_capabilities (conversation_id, capability, granted_at)
             VALUES (?1, ?2, ?3)",
            params![conversation_id, cap_to_str(capability), now],
        )
        .db()?;
        Ok(ConversationCapability {
            conversation_id: conversation_id.to_string(),
            capability,
            granted_at: now,
        })
    }

    pub fn revoke_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM conversation_capabilities WHERE conversation_id = ?1 AND capability = ?2",
                params![conversation_id, cap_to_str(capability)],
            )
            .db()?;
        Ok(affected > 0)
    }

    pub fn update_conversation_browser_state(
        &self,
        conversation_id: &str,
        profile_id: Option<Option<&str>>,
        state: Option<BrowserControlState>,
        space_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        let clean = |value: Option<Option<&str>>| {
            value.flatten().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned)
        };
        self.lock_conn()?.execute(
            "UPDATE conversations SET
             browser_profile_id = CASE WHEN ?1 THEN ?2 ELSE browser_profile_id END,
             browser_control_state = COALESCE(?3, browser_control_state),
             browser_space_id = CASE WHEN ?4 THEN ?5 ELSE browser_space_id END,
             updated_at = ?6 WHERE id = ?7",
            params![profile_id.is_some(), clean(profile_id), state.map(control_state_to_str),
                    space_id.is_some(), clean(space_id), Utc::now().to_rfc3339(), conversation_id],
        ).db()?;
        self.get_conversation(conversation_id)
    }

    /// Rebind only if the closed space is still the persisted active one.
    pub fn rebind_after_browser_space_release(&self, conversation_id: &str, released: &str, replacement: Option<&str>) -> AppResult<()> {
        self.lock_conn()?.execute(
            "UPDATE conversations SET browser_space_id = ?1, browser_control_state = 'idle', updated_at = ?2
             WHERE id = ?3 AND browser_space_id = ?4",
            params![replacement, Utc::now().to_rfc3339(), conversation_id, released],
        ).db()?;
        Ok(())
    }
}
