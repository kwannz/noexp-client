//! 职责：外部记忆宫殿的 Qdrant REST v1 存储实现（按宫殿隔离 collection、服务端全文索引检索、按需游标分页与级联清理）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest`、`uuid` 与 `crate::outbound`。
//! 核心不变量/约束：每次出站请求经 `PinnedResolver` 单次解析固定 IP 且禁重定向；按 `(endpoint, collection)` 缓存建表与全文 payload 索引。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use kernel::{
    estimate_tokens, AppError, AppResult, MemoryEntry, MemorySearchHit, MemorySource, MemoryStore,
    Secret,
};

const QDRANT_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_ROOM: &str = "general";
const SCROLL_PAGE_SIZE: usize = 1_000;

/// Per-palace Qdrant connection settings resolved dynamically (via `Store` + `PalaceSecretStore`, ADR-017).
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
        return Err(AppError::InvalidInput("Palace ID cannot be empty".into()));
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

fn entry_id_to_qdrant_point_id(entry_id: &str) -> String {
    if let Ok(parsed) = Uuid::parse_str(entry_id) {
        return parsed.to_string();
    }
    let (mut h1, mut h2) = (0xcbf29ce484222325_u64, 0x84222325cbf29ce4_u64);
    for &b in entry_id.as_bytes() {
        h1 = (h1 ^ u64::from(b)).wrapping_mul(0x100000001b3);
        h2 = h2.wrapping_mul(0x100000001b3) ^ u64::from(b).wrapping_add(0x9e);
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

fn payload_to_entry(palace_id: &str, p: &Value) -> Option<MemoryEntry> {
    let str_at = |k| p.get(k).and_then(Value::as_str);
    Some(MemoryEntry {
        id: str_at("entry_id")?.to_string(),
        palace_id: str_at("palace_id").unwrap_or(palace_id).to_string(),
        room: str_at("room").unwrap_or(DEFAULT_ROOM).to_string(),
        content: str_at("content")?.to_string(),
        source: parse_source(str_at("source")),
        conversation_id: str_at("conversation_id").map(str::to_owned),
        message_id: str_at("message_id").map(str::to_owned),
        created_at: str_at("created_at").unwrap_or("").to_string(),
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

async fn ensure_ok(resp: Response, label: &str) -> AppResult<Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_else(|_| String::new());
    Err(AppError::Gateway(format!(
        "{label} returned HTTP {status}: {body}"
    )))
}

#[derive(Deserialize)]
struct QdrantScrollResponse {
    result: QdrantScrollResult,
}

#[derive(Deserialize)]
struct QdrantScrollResult {
    points: Vec<QdrantScrollPoint>,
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
pub struct QdrantMemoryStore {
    client: Client,
    resolver: Arc<crate::outbound::PinnedResolver>,
    resolve_endpoint: PalaceEndpointResolver,
    list_palace_ids: PalaceIdLister,
    touched_palaces: Mutex<HashSet<String>>,
    ensured_collections: Mutex<HashSet<(String, String)>>,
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
            ensured_collections: Mutex::new(HashSet::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_dns_lookup(
        base_url: impl Into<String>,
        api_key: Option<Secret>,
        dns_lookup: crate::outbound::DnsLookup,
        timeout: Duration,
    ) -> AppResult<Self> {
        let ep = QdrantPalaceEndpoint {
            base_url: base_url.into(),
            api_key,
        };
        Self::build(
            Arc::new(move |_| Ok(ep.clone())),
            Arc::new(|| Ok(Vec::new())),
            dns_lookup,
            timeout,
        )
    }

    pub fn single(base_url: impl Into<String>, api_key: Option<Secret>) -> AppResult<Self> {
        let ep = QdrantPalaceEndpoint {
            base_url: base_url.into(),
            api_key,
        };
        Self::new(
            Arc::new(move |_| Ok(ep.clone())),
            Arc::new(|| Ok(Vec::new())),
        )
    }

    async fn prepare_palace(
        &self,
        palace_id: &str,
    ) -> AppResult<(
        QdrantPalaceEndpoint,
        String,
        String,
        Option<crate::outbound::PinLease>,
    )> {
        let endpoint = (self.resolve_endpoint)(palace_id)?;
        let collection = qdrant_collection_name(palace_id)?;
        let (base, lease) = self
            .resolver
            .prepare_base_url(&endpoint.base_url, true)
            .await?;
        Ok((endpoint, collection, base, lease))
    }

    fn auth(
        &self,
        req: reqwest::RequestBuilder,
        api_key: &Option<Secret>,
    ) -> reqwest::RequestBuilder {
        match api_key.as_ref().filter(|s| !s.is_empty()) {
            Some(secret) => req.header("api-key", secret.expose()),
            None => req,
        }
    }

    fn set_ensured(&self, base: &str, collection: &str, ensured: bool) {
        if let Ok(mut g) = self.ensured_collections.lock() {
            let key = (base.to_string(), collection.to_string());
            if ensured {
                g.insert(key);
            } else {
                g.remove(&key);
            }
        }
    }

    async fn ensure_collection(
        &self,
        base: &str,
        api_key: &Option<Secret>,
        collection: &str,
    ) -> AppResult<()> {
        if self
            .ensured_collections
            .lock()
            .is_ok_and(|g| g.contains(&(base.to_string(), collection.to_string())))
        {
            return Ok(());
        }
        let col_url = format!("{base}/collections/{collection}");
        let check = self
            .auth(self.client.get(&col_url), api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant collection check failed: {e}")))?;
        if !check.status().is_success() {
            if check.status().as_u16() != 404 {
                ensure_ok(check, "Qdrant collection check").await?;
            } else {
                let create = self
                    .auth(
                        self.client.put(&col_url).json(&json!({ "vectors": {} })),
                        api_key,
                    )
                    .send()
                    .await
                    .map_err(|e| {
                        AppError::Gateway(format!("Qdrant collection creation failed: {e}"))
                    })?;
                ensure_ok(create, "Qdrant collection creation").await?;
            }
        }
        let index_url = format!("{base}/collections/{collection}/index?wait=true");
        for (field_name, field_schema) in [
            ("content", "text"),
            ("room", "text"),
            ("created_at", "keyword"),
        ] {
            let body = json!({ "field_name": field_name, "field_schema": field_schema });
            let resp = self
                .auth(self.client.put(&index_url).json(&body), api_key)
                .send()
                .await
                .map_err(|e| {
                    AppError::Gateway(format!(
                        "Qdrant payload index setup ({field_name}) failed: {e}"
                    ))
                })?;
            ensure_ok(resp, &format!("Qdrant payload index setup ({field_name})")).await?;
        }
        self.set_ensured(base, collection, true);
        Ok(())
    }

    fn build_filter(room: Option<&str>, query: Option<&str>) -> Option<Value> {
        let clean_room = room.map(str::trim).filter(|r| !r.is_empty());
        let text_should = query.map(str::trim).filter(|q| !q.is_empty()).map(|q| {
            let mut terms: Vec<&str> = q
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            terms.dedup();
            if terms.is_empty() {
                terms.push(q);
            }
            terms
                .into_iter()
                .take(16)
                .flat_map(|t| {
                    [
                        json!({ "key": "content", "match": { "text": t } }),
                        json!({ "key": "room", "match": { "text": t } }),
                    ]
                })
                .collect::<Vec<_>>()
        });
        match (clean_room, text_should) {
            (None, None) => None,
            (Some(r), None) => {
                Some(json!({ "must": [{ "key": "room", "match": { "value": r } }] }))
            }
            (None, Some(s)) => Some(json!({ "should": s })),
            (Some(r), Some(s)) => Some(json!({
                "must": [{ "key": "room", "match": { "value": r } }, { "should": s }]
            })),
        }
    }

    async fn scroll_all(
        &self,
        palace_id: &str,
        room: Option<&str>,
        purpose: &str,
    ) -> AppResult<Vec<MemoryEntry>> {
        let (mut all, mut offset, filter) =
            (Vec::new(), None::<Value>, Self::build_filter(room, None));
        loop {
            let Some((page, next)) = self
                .scroll_filtered_page(
                    palace_id,
                    filter.as_ref(),
                    SCROLL_PAGE_SIZE,
                    offset.as_ref(),
                    None,
                )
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
                Some(n) if offset.as_ref() == Some(&n) => {
                    return Err(AppError::Gateway(format!(
                        "Qdrant scroll did not advance past offset {n} during {purpose} of palace {palace_id}"
                    )));
                }
                Some(n) => offset = Some(n),
            }
        }
    }

    async fn scroll_filtered_page(
        &self,
        palace_id: &str,
        filter: Option<&Value>,
        limit: usize,
        offset: Option<&Value>,
        order_by: Option<&Value>,
    ) -> AppResult<Option<(Vec<MemoryEntry>, Option<Value>)>> {
        let (endpoint, collection, base, _pin_lease) = self.prepare_palace(palace_id).await?;
        let url = format!("{base}/collections/{collection}/points/scroll");
        let mut body = json!({
            "limit": limit.max(1),
            "with_payload": true,
            "with_vector": false
        });
        if let Some(f) = filter {
            body["filter"] = f.clone();
        }
        if let Some(off) = offset {
            body["offset"] = off.clone();
        }
        if let Some(ord) = order_by {
            body["order_by"] = ord.clone();
        }

        let mut resp = self
            .auth(self.client.post(&url).json(&body), &endpoint.api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant scroll failed: {e}")))?;
        if resp.status().as_u16() == 400 && order_by.is_some() {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("order_by");
            }
            resp = self
                .auth(self.client.post(&url).json(&body), &endpoint.api_key)
                .send()
                .await
                .map_err(|e| AppError::Gateway(format!("Qdrant scroll retry failed: {e}")))?;
        }
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let parsed: QdrantScrollResponse = ensure_ok(resp, "Qdrant scroll")
            .await?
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
        Ok(Some((
            entries,
            parsed.result.next_page_offset.filter(|v| !v.is_null()),
        )))
    }

    async fn delete_points_body(
        &self,
        palace_id: &str,
        body: Value,
        label: &str,
    ) -> AppResult<bool> {
        let (endpoint, collection, base, _pin_lease) = self.prepare_palace(palace_id).await?;
        let url = format!("{base}/collections/{collection}/points/delete?wait=true");
        let resp = self
            .auth(self.client.post(&url).json(&body), &endpoint.api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("{label} failed: {e}")))?;
        if resp.status().as_u16() == 404 {
            return Ok(false);
        }
        ensure_ok(resp, label).await?;
        Ok(true)
    }

    /// Cursor-paginated list over Qdrant using server-side room + full-text payload filters.
    pub async fn list_page(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
        cursor: Option<&Value>,
    ) -> AppResult<(Vec<MemoryEntry>, Option<Value>)> {
        if limit == 0 {
            return Ok((Vec::new(), None));
        }
        let filter = Self::build_filter(room, query);
        let order_by = cursor
            .is_none()
            .then(|| json!({ "key": "created_at", "direction": "desc" }));
        let Some((mut entries, next)) = self
            .scroll_filtered_page(palace_id, filter.as_ref(), limit, cursor, order_by.as_ref())
            .await?
        else {
            return Ok((Vec::new(), None));
        };
        if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
            let q_low = q.to_lowercase();
            entries.retain(|e| {
                e.content.to_lowercase().contains(&q_low) || e.room.to_lowercase().contains(&q_low)
            });
        }
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok((entries, next))
    }
}

#[async_trait]
impl MemoryStore for QdrantMemoryStore {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        let palace_id = entry.palace_id.trim();
        if palace_id.is_empty() {
            return Err(AppError::InvalidInput(
                "MemoryEntry.palace_id cannot be empty".into(),
            ));
        }
        let content = entry.content.trim();
        if content.is_empty() {
            return Err(AppError::InvalidInput(
                "Memory content cannot be empty".into(),
            ));
        }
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
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs())
                    .to_string()
            } else {
                entry.created_at.clone()
            },
        };

        let (endpoint, collection, base, _pin_lease) = self.prepare_palace(palace_id).await?;
        self.ensure_collection(&base, &endpoint.api_key, &collection)
            .await?;

        let point_id = entry_id_to_qdrant_point_id(&saved.id);
        let payload = json!({
            "entry_id": saved.id, "palace_id": saved.palace_id, "room": saved.room,
            "content": saved.content, "source": source_to_str(saved.source),
            "conversation_id": saved.conversation_id, "message_id": saved.message_id,
            "created_at": saved.created_at,
        });
        let points_url = format!("{base}/collections/{collection}/points?wait=true");
        let upsert = QdrantUpsertBody {
            points: vec![json!({"id": point_id, "payload": payload, "vector": {}})],
        };
        let mut resp = self
            .auth(
                self.client.put(&points_url).json(&upsert),
                &endpoint.api_key,
            )
            .send()
            .await
            .map_err(|err| AppError::Gateway(format!("Qdrant save failed: {err}")))?;
        if resp.status().as_u16() == 404 {
            self.set_ensured(&base, &collection, false);
            self.ensure_collection(&base, &endpoint.api_key, &collection)
                .await?;
            resp = self
                .auth(
                    self.client.put(&points_url).json(&upsert),
                    &endpoint.api_key,
                )
                .send()
                .await
                .map_err(|err| AppError::Gateway(format!("Qdrant save retry failed: {err}")))?;
        }
        ensure_ok(resp, "Qdrant upsert").await?;
        if let Ok(mut guard) = self.touched_palaces.lock() {
            guard.insert(palace_id.to_string());
        }
        Ok(saved)
    }

    async fn search(
        &self,
        palace_id: &str,
        query: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        let clean_q = query.trim();
        if limit == 0 || clean_q.is_empty() {
            return Ok(Vec::new());
        }
        let filter = Self::build_filter(room, Some(clean_q));
        let fetch_cap = limit.saturating_mul(4).clamp(32, SCROLL_PAGE_SIZE);
        let Some((entries, _)) = self
            .scroll_filtered_page(palace_id, filter.as_ref(), fetch_cap, None, None)
            .await?
        else {
            return Ok(Vec::new());
        };
        let mut hits: Vec<MemorySearchHit> = entries
            .into_iter()
            .filter_map(|entry| {
                let score = keyword_overlap_score(clean_q, &entry.content, &entry.room);
                (score > 0.0).then(|| MemorySearchHit {
                    tokens: estimate_tokens(&entry.content) as usize,
                    entry,
                    score,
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
        let fetch_limit = if query.is_some_and(|q| !q.trim().is_empty()) {
            limit.saturating_mul(2).clamp(limit, SCROLL_PAGE_SIZE)
        } else {
            limit
        };
        let (mut entries, _) = self
            .list_page(palace_id, room, query, fetch_limit, None)
            .await?;
        entries.truncate(limit);
        Ok(entries)
    }

    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool> {
        let point_id = entry_id_to_qdrant_point_id(entry_id);
        self.delete_points_body(palace_id, json!({ "points": [point_id] }), "Qdrant delete")
            .await
    }

    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let conv_id = conversation_id.trim();
        if conv_id.is_empty() {
            return Ok(0);
        }
        let mut ids: HashSet<String> = (self.list_palace_ids)()?.into_iter().collect();
        if let Ok(guard) = self.touched_palaces.lock() {
            ids.extend(guard.iter().cloned());
        }
        let body = json!({
            "filter": {
                "must": [
                    { "key": "conversation_id", "match": { "value": conv_id } },
                    { "key": "source", "match": { "value": "auto_distill" } }
                ]
            }
        });
        let mut processed = 0usize;
        for pid in ids {
            if self
                .delete_points_body(&pid, body.clone(), "Qdrant cascade delete")
                .await?
            {
                processed += 1;
            }
        }
        Ok(processed)
    }

    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> {
        self.scroll_all(palace_id, None, "export").await
    }

    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let mut count = 0usize;
        for item in entries.iter().filter(|e| !e.content.trim().is_empty()) {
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
