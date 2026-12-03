//! 职责：外部记忆宫殿的 Qdrant REST v1 存储实现（按宫殿隔离 collection、全量翻页关键词检索与级联清理）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest`、`uuid` 与 `crate::outbound`。
//! 核心不变量/约束：每次出站请求先经 `PinnedResolver` 校验 URL 并单次解析固定 IP（消除 DNS rebinding TOCTOU），且恒禁用 HTTP 重定向以防凭据或内网探测泄漏。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};

const QDRANT_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_ROOM: &str = "general";
/// Points requested per scroll call while reading a whole palace (export, search, list).
const SCROLL_PAGE_SIZE: usize = 1_000;

/// Per-palace Qdrant connection settings resolved dynamically (via `Store` + the per-palace 0600 key file of `PalaceSecretStore` in `app::memory_router`, ADR-017).
#[derive(Debug, Clone)]
pub struct QdrantPalaceEndpoint {
    pub base_url: String,
    pub api_key: Option<Secret>,
}

pub type PalaceEndpointResolver =
    Arc<dyn Fn(&str) -> AppResult<QdrantPalaceEndpoint> + Send + Sync>;
pub type PalaceIdLister = Arc<dyn Fn() -> AppResult<Vec<String>> + Send + Sync>;

/// Sanitizes a palace ID into an isolated Qdrant collection name (`noexp_palace_<id>`).
pub fn qdrant_collection_name(palace_id: &str) -> AppResult<String> {
    let trimmed = palace_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Palace ID cannot be empty".to_string(),
        ));
    }
    let clean: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() || clean.chars().all(|c| c == '_') {
        return Err(AppError::InvalidInput(format!(
            "Invalid palace ID for Qdrant collection: {palace_id}"
        )));
    }
    Ok(format!("noexp_palace_{clean}"))
}

/// Deterministic UUID string for a memory entry ID (Qdrant point IDs accept UUID or u64).
fn entry_id_to_qdrant_point_id(entry_id: &str) -> String {
    if let Ok(parsed) = Uuid::parse_str(entry_id) {
        return parsed.to_string();
    }
    // Deterministic 128-bit FNV-like fold into RFC-4122 v4-shaped UUID without extra deps
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in entry_id.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 = h2.wrapping_mul(0x100000001b3);
        h2 ^= u64::from(b).wrapping_add(0x9e);
    }
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&h1.to_be_bytes());
    bytes[8..].copy_from_slice(&h2.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes).to_string()
}

fn source_to_str(source: MemorySource) -> &'static str {
    match source {
        MemorySource::AutoDistill => "auto_distill",
        MemorySource::ExplicitUser => "explicit_user",
        MemorySource::ExplicitModel => "explicit_model",
        MemorySource::ToolArtifact => "tool_artifact",
    }
}

fn parse_source(raw: Option<&str>) -> MemorySource {
    match raw {
        Some("auto_distill") => MemorySource::AutoDistill,
        Some("explicit_model") => MemorySource::ExplicitModel,
        Some("tool_artifact") => MemorySource::ToolArtifact,
        _ => MemorySource::ExplicitUser,
    }
}

fn payload_to_entry(palace_id: &str, payload: &Value) -> Option<MemoryEntry> {
    let id = payload.get("entry_id").and_then(Value::as_str)?.to_string();
    let content = payload.get("content").and_then(Value::as_str)?.to_string();
    let room = payload
        .get("room")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_ROOM)
        .to_string();
    let source = parse_source(payload.get("source").and_then(Value::as_str));
    let conversation_id = payload
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let message_id = payload
        .get("message_id")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let created_at = payload
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(MemoryEntry {
        id,
        palace_id: payload
            .get("palace_id")
            .and_then(Value::as_str)
            .unwrap_or(palace_id)
            .to_string(),
        room,
        content,
        source,
        conversation_id,
        message_id,
        created_at,
    })
}

fn keyword_overlap_score(query: &str, content: &str, room: &str) -> f32 {
    let q_lower = query.trim().to_lowercase();
    if q_lower.is_empty() {
        return 0.0;
    }
    let hay = format!("{room} {content}").to_lowercase();
    if hay.contains(&q_lower) {
        return 1.0;
    }
    let terms: Vec<&str> = q_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if terms.is_empty() {
        return 0.0;
    }
    let matched = terms.iter().filter(|t| hay.contains(*t)).count();
    (matched as f32) / (terms.len() as f32)
}

#[derive(Deserialize)]
struct QdrantScrollResponse {
    result: QdrantScrollResult,
}

#[derive(Deserialize)]
struct QdrantScrollResult {
    points: Vec<QdrantScrollPoint>,
    /// Point id that starts the next page; absent or null on the last page.
    #[serde(default)]
    next_page_offset: Option<Value>,
}

#[derive(Deserialize)]
struct QdrantScrollPoint {
    payload: Option<Value>,
}

#[derive(Serialize)]
struct QdrantUpsertBody {
    points: Vec<Value>,
}

/// External Qdrant JSON REST v1 backend (`crates/net`, Section 6.6).
/// Reuses `reqwest` with zero additional dependencies and isolates each palace
/// into its own dedicated Qdrant collection (`noexp_palace_<id>`).
pub struct QdrantMemoryStore {
    client: Client,
    resolver: Arc<crate::outbound::PinnedResolver>,
    resolve_endpoint: PalaceEndpointResolver,
    list_palace_ids: PalaceIdLister,
    touched_palaces: Mutex<HashSet<String>>,
}

impl QdrantMemoryStore {
    pub fn new(
        resolve_endpoint: PalaceEndpointResolver,
        list_palace_ids: PalaceIdLister,
    ) -> AppResult<Self> {
        Self::build(
            resolve_endpoint,
            list_palace_ids,
            crate::outbound::system_dns_lookup(),
            QDRANT_TIMEOUT,
        )
    }

    fn build(
        resolve_endpoint: PalaceEndpointResolver,
        list_palace_ids: PalaceIdLister,
        dns_lookup: crate::outbound::DnsLookup,
        timeout: Duration,
    ) -> AppResult<Self> {
        crate::ensure_rustls_provider();
        let resolver = crate::outbound::PinnedResolver::new(dns_lookup, true);
        let client = Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .proxy(crate::proxy::for_reqwest())
            .dns_resolver(Arc::clone(&resolver))
            .build()
            .map_err(|e| AppError::Gateway(format!("Failed to build Qdrant HTTP client: {e}")))?;
        Ok(Self {
            client,
            resolver,
            resolve_endpoint,
            list_palace_ids,
            touched_palaces: Mutex::new(HashSet::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_dns_lookup(
        base_url: impl Into<String>,
        api_key: Option<Secret>,
        dns_lookup: crate::outbound::DnsLookup,
        timeout: Duration,
    ) -> AppResult<Self> {
        let endpoint = QdrantPalaceEndpoint {
            base_url: base_url.into(),
            api_key,
        };
        let resolver: PalaceEndpointResolver = Arc::new(move |_| Ok(endpoint.clone()));
        let lister: PalaceIdLister = Arc::new(|| Ok(Vec::new()));
        Self::build(resolver, lister, dns_lookup, timeout)
    }

    /// Convenience constructor targeting a single Qdrant endpoint (useful in tests and single-cluster setups).
    pub fn single(base_url: impl Into<String>, api_key: Option<Secret>) -> AppResult<Self> {
        let endpoint = QdrantPalaceEndpoint {
            base_url: base_url.into(),
            api_key,
        };
        let resolver: PalaceEndpointResolver = Arc::new(move |_| Ok(endpoint.clone()));
        let lister: PalaceIdLister = Arc::new(|| Ok(Vec::new()));
        Self::new(resolver, lister)
    }

    async fn prepare_endpoint(
        &self,
        endpoint: &QdrantPalaceEndpoint,
    ) -> AppResult<(String, Option<crate::outbound::PinLease>)> {
        self.resolver
            .prepare_base_url(&endpoint.base_url, true)
            .await
    }

    fn record_touched(&self, palace_id: &str) {
        if let Ok(mut guard) = self.touched_palaces.lock() {
            guard.insert(palace_id.to_string());
        }
    }

    fn auth_builder(
        &self,
        req: reqwest::RequestBuilder,
        api_key: &Option<Secret>,
    ) -> reqwest::RequestBuilder {
        if let Some(ref secret) = api_key {
            if !secret.is_empty() {
                return req.header("api-key", secret.expose());
            }
        }
        req
    }

    async fn ensure_collection(
        &self,
        base: &str,
        api_key: &Option<Secret>,
        collection: &str,
    ) -> AppResult<()> {
        let get_url = format!("{base}/collections/{collection}");
        let check_resp = self
            .auth_builder(self.client.get(&get_url), api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant collection check failed: {e}")))?;
        if check_resp.status().is_success() {
            return Ok(());
        }
        if check_resp.status().as_u16() != 404 {
            let status = check_resp.status().as_u16();
            let body = check_resp.text().await.unwrap_or_else(|_| String::new());
            return Err(AppError::Gateway(format!(
                "Qdrant collection check returned HTTP {status}: {body}"
            )));
        }

        // Memories are found by keyword over the payload; the collection holds no vectors.
        let create_body = json!({ "vectors": {} });
        let create_resp = self
            .auth_builder(self.client.put(&get_url).json(&create_body), api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant collection creation failed: {e}")))?;
        if !create_resp.status().is_success() {
            let status = create_resp.status().as_u16();
            let body = create_resp.text().await.unwrap_or_else(|_| String::new());
            return Err(AppError::Gateway(format!(
                "Qdrant collection creation returned HTTP {status}: {body}"
            )));
        }
        Ok(())
    }

    /// Every entry of the palace (only `room`'s when given), paging through the whole collection
    /// by `next_page_offset`. A palace nothing was saved to yet (HTTP 404 on the first page) has
    /// no entries. A collection that disappears, or a server that stops advancing, mid-way is an
    /// error naming `purpose` and how many entries were read, never a partial result.
    async fn scroll_all(
        &self,
        palace_id: &str,
        room: Option<&str>,
        purpose: &str,
    ) -> AppResult<Vec<MemoryEntry>> {
        let mut all = Vec::new();
        let mut offset: Option<Value> = None;
        loop {
            let Some((page, next)) = self
                .scroll_page(palace_id, room, SCROLL_PAGE_SIZE, offset.as_ref())
                .await?
            else {
                if offset.is_none() {
                    return Ok(all);
                }
                return Err(AppError::Gateway(format!(
                    "Qdrant collection for palace {palace_id} disappeared during {purpose} after {} entries",
                    all.len()
                )));
            };
            all.extend(page);
            match next {
                None => return Ok(all),
                Some(next) if offset.as_ref() == Some(&next) => {
                    return Err(AppError::Gateway(format!(
                        "Qdrant scroll did not advance past offset {next} during {purpose} of palace {palace_id}"
                    )));
                }
                Some(next) => offset = Some(next),
            }
        }
    }

    /// One scroll call. `None` when the collection does not exist (HTTP 404); otherwise the
    /// page's entries and the offset that starts the next page (`None` on the last page).
    async fn scroll_page(
        &self,
        palace_id: &str,
        room: Option<&str>,
        limit: usize,
        offset: Option<&Value>,
    ) -> AppResult<Option<(Vec<MemoryEntry>, Option<Value>)>> {
        let endpoint = (self.resolve_endpoint)(palace_id)?;
        let collection = qdrant_collection_name(palace_id)?;
        let (base, _pin_lease) = self.prepare_endpoint(&endpoint).await?;
        let url = format!("{base}/collections/{collection}/points/scroll");

        let mut body = json!({
            "limit": limit.max(1),
            "with_payload": true,
            "with_vector": false
        });
        if let Some(clean_room) = room.map(str::trim).filter(|r| !r.is_empty()) {
            body["filter"] = json!({
                "must": [{ "key": "room", "match": { "value": clean_room } }]
            });
        }
        if let Some(offset) = offset {
            body["offset"] = offset.clone();
        }

        let resp = self
            .auth_builder(self.client.post(&url).json(&body), &endpoint.api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant scroll failed: {e}")))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_else(|_| String::new());
            return Err(AppError::Gateway(format!(
                "Qdrant scroll returned HTTP {status}: {text}"
            )));
        }
        let parsed: QdrantScrollResponse = resp
            .json()
            .await
            .map_err(|e| AppError::Gateway(format!("Invalid Qdrant scroll response: {e}")))?;
        let entries = parsed
            .result
            .points
            .into_iter()
            .filter_map(|pt| {
                pt.payload
                    .as_ref()
                    .and_then(|p| payload_to_entry(palace_id, p))
            })
            .collect();
        let next = parsed.result.next_page_offset.filter(|v| !v.is_null());
        Ok(Some((entries, next)))
    }
}

#[async_trait]
impl MemoryStore for QdrantMemoryStore {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        let palace_id = entry.palace_id.trim();
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput(
                "MemoryEntry.palace_id cannot be empty".to_string(),
            ));
        }
        let content = entry.content.trim();
        if content.is_empty() {
            return Err(AppError::InvalidInput(
                "Memory content cannot be empty".to_string(),
            ));
        }

        let endpoint = (self.resolve_endpoint)(palace_id)?;
        let collection = qdrant_collection_name(palace_id)?;
        let saved = MemoryEntry {
            id: if entry.id.trim().is_empty() {
                Uuid::new_v4().to_string()
            } else {
                entry.id.trim().to_string()
            },
            palace_id: palace_id.to_string(),
            room: if entry.room.trim().is_empty() {
                DEFAULT_ROOM.to_string()
            } else {
                entry.room.trim().to_string()
            },
            content: content.to_string(),
            source: entry.source,
            conversation_id: entry.conversation_id.clone(),
            message_id: entry.message_id.clone(),
            created_at: if entry.created_at.trim().is_empty() {
                let secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("{secs}")
            } else {
                entry.created_at.clone()
            },
        };

        let (base, _pin_lease) = self.prepare_endpoint(&endpoint).await?;
        self.ensure_collection(&base, &endpoint.api_key, &collection)
            .await?;

        let point_id = entry_id_to_qdrant_point_id(&saved.id);
        let payload = json!({
            "entry_id": saved.id, "palace_id": saved.palace_id, "room": saved.room, "content": saved.content,
            "source": source_to_str(saved.source), "conversation_id": saved.conversation_id,
            "message_id": saved.message_id, "created_at": saved.created_at,
        });
        let points = format!("{base}/collections/{collection}/points");
        let point = json!({"id":point_id,"payload":payload,"vector":{}});
        let request = self
            .client
            .put(format!("{points}?wait=true"))
            .json(&QdrantUpsertBody {
                points: vec![point],
            });
        let resp = self
            .auth_builder(request, &endpoint.api_key)
            .send()
            .await
            .map_err(|err| AppError::Gateway(format!("Qdrant save failed: {err}")))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_else(|_| String::new());
            return Err(AppError::Gateway(format!(
                "Qdrant upsert returned HTTP {status}: {body}"
            )));
        }
        self.record_touched(palace_id);
        Ok(saved)
    }

    async fn search(
        &self,
        palace_id: &str,
        query: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        // Keyword search: score lexical overlap over every payload in the palace (INFRA-01e).
        let entries = self.scroll_all(palace_id, room, "search").await?;
        let mut hits: Vec<MemorySearchHit> = entries
            .into_iter()
            .filter_map(|entry| {
                let score = keyword_overlap_score(query, &entry.content, &entry.room);
                if score <= 0.0 {
                    return None;
                }
                let tokens = estimate_tokens(&entry.content) as usize;
                Some(MemorySearchHit {
                    entry,
                    score,
                    tokens,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    async fn list(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        // Filter and newest-first order over the whole palace, not one scroll page (INFRA-01e).
        let mut entries = self.scroll_all(palace_id, room, "list").await?;
        if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
            let q_lower = q.to_lowercase();
            entries.retain(|e| {
                e.content.to_lowercase().contains(&q_lower)
                    || e.room.to_lowercase().contains(&q_lower)
            });
        }
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        entries.truncate(limit);
        Ok(entries)
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let endpoint = (self.resolve_endpoint)(palace_id)?;
        let collection = qdrant_collection_name(palace_id)?;
        let (base, _pin_lease) = self.prepare_endpoint(&endpoint).await?;
        let url = format!("{base}/collections/{collection}/points/delete?wait=true");
        let point_id = entry_id_to_qdrant_point_id(entry_id);
        let resp = self
            .auth_builder(
                self.client
                    .post(&url)
                    .json(&json!({ "points": [point_id] })),
                &endpoint.api_key,
            )
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant delete failed: {e}")))?;
        if resp.status().as_u16() == 404 {
            return Ok(false);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_else(|_| String::new());
            return Err(AppError::Gateway(format!(
                "Qdrant delete returned HTTP {status}: {text}"
            )));
        }
        Ok(true)
    }

    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let conv_id = conversation_id.trim();
        if conv_id.is_empty() {
            return Ok(0);
        }
        let mut ids: HashSet<String> = (self.list_palace_ids)()?.into_iter().collect();
        if let Ok(guard) = self.touched_palaces.lock() {
            for pid in guard.iter() {
                ids.insert(pid.clone());
            }
        }
        let mut processed = 0usize;
        for palace_id in ids {
            let endpoint = (self.resolve_endpoint)(&palace_id)?;
            let collection = qdrant_collection_name(&palace_id)?;
            let (base, _pin_lease) = self.prepare_endpoint(&endpoint).await?;
            let url = format!("{base}/collections/{collection}/points/delete?wait=true");
            let body = json!({
                "filter": {
                    "must": [
                        { "key": "conversation_id", "match": { "value": conv_id } },
                        { "key": "source", "match": { "value": "auto_distill" } }
                    ]
                }
            });
            let resp = self
                .auth_builder(self.client.post(&url).json(&body), &endpoint.api_key)
                .send()
                .await
                .map_err(|e| AppError::Gateway(format!("Qdrant cascade delete failed: {e}")))?;
            if resp.status().as_u16() == 404 {
                continue;
            }
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let text = resp.text().await.unwrap_or_else(|_| String::new());
                return Err(AppError::Gateway(format!(
                    "Qdrant cascade delete returned HTTP {status}: {text}"
                )));
            }
            processed += 1;
        }
        Ok(processed)
    }

    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> {
        self.scroll_all(palace_id, None, "export").await
    }

    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let mut count = 0usize;
        for item in entries {
            if item.content.trim().is_empty() {
                continue;
            }
            let mut copy = item.clone();
            copy.palace_id = palace_id.to_string();
            let _saved = self.save(&copy).await?;
            count += 1;
        }
        Ok(count)
    }

    async fn rebuild_index(&self, _palace_id: &str) -> AppResult<usize> {
        Err(AppError::InvalidInput(
            "Qdrant manages its own indexes. Local index rebuild is available for SQLite palaces."
                .into(),
        ))
    }
}

#[cfg(test)]
mod tests;
