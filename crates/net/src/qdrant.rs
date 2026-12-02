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

/// Per-palace Qdrant connection settings resolved dynamically (via `Store` + the per-palace 0600 key file of `PalaceSecretStore` in `app::memory_router`, ADR-017).
#[derive(Debug, Clone)]
pub struct QdrantPalaceEndpoint {
    pub base_url: String,
    pub api_key: Option<Secret>,
    pub embedding_dim: u32,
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
struct QdrantSearchResponse {
    result: Vec<QdrantScoredPoint>,
}

#[derive(Deserialize)]
struct QdrantScoredPoint {
    score: f32,
    payload: Option<Value>,
}

#[derive(Deserialize)]
struct QdrantScrollResponse {
    result: QdrantScrollResult,
}

#[derive(Deserialize)]
struct QdrantScrollResult {
    points: Vec<QdrantScrollPoint>,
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
    resolve_endpoint: PalaceEndpointResolver,
    list_palace_ids: PalaceIdLister,
    touched_palaces: Mutex<HashSet<String>>,
}

impl QdrantMemoryStore {
    pub fn new(
        resolve_endpoint: PalaceEndpointResolver,
        list_palace_ids: PalaceIdLister,
    ) -> AppResult<Self> {
        let client = Client::builder()
            .timeout(QDRANT_TIMEOUT)
            .build()
            .map_err(|e| AppError::Gateway(format!("Failed to build Qdrant HTTP client: {e}")))?;
        Ok(Self {
            client,
            resolve_endpoint,
            list_palace_ids,
            touched_palaces: Mutex::new(HashSet::new()),
        })
    }

    /// Convenience constructor targeting a single Qdrant endpoint (useful in tests and single-cluster setups).
    pub fn single(
        base_url: impl Into<String>,
        api_key: Option<Secret>,
        embedding_dim: u32,
    ) -> AppResult<Self> {
        let endpoint = QdrantPalaceEndpoint {
            base_url: base_url.into(),
            api_key,
            embedding_dim: embedding_dim.max(1),
        };
        let resolver: PalaceEndpointResolver = Arc::new(move |_| Ok(endpoint.clone()));
        let lister: PalaceIdLister = Arc::new(|| Ok(Vec::new()));
        Self::new(resolver, lister)
    }

    fn record_touched(&self, palace_id: &str) {
        if let Ok(mut guard) = self.touched_palaces.lock() {
            guard.insert(palace_id.to_string());
        }
    }

    fn auth_builder(&self, req: reqwest::RequestBuilder, api_key: &Option<Secret>) -> reqwest::RequestBuilder {
        if let Some(ref secret) = api_key {
            if !secret.is_empty() {
                return req.header("api-key", secret.expose());
            }
        }
        req
    }

    async fn ensure_collection(
        &self,
        endpoint: &QdrantPalaceEndpoint,
        collection: &str,
        vector_dim: usize,
    ) -> AppResult<()> {
        let base = endpoint.base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(AppError::InvalidInput(
                "Qdrant external URL cannot be empty".to_string(),
            ));
        }
        let get_url = format!("{base}/collections/{collection}");
        let check_resp = self
            .auth_builder(self.client.get(&get_url), &endpoint.api_key)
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

        let dim = vector_dim.max(endpoint.embedding_dim.max(1) as usize);
        let create_body = json!({
            "vectors": {
                "size": dim,
                "distance": "Cosine"
            }
        });
        let create_resp = self
            .auth_builder(self.client.put(&get_url).json(&create_body), &endpoint.api_key)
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

    async fn scroll_entries(
        &self,
        palace_id: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>> {
        let endpoint = (self.resolve_endpoint)(palace_id)?;
        let collection = qdrant_collection_name(palace_id)?;
        let base = endpoint.base_url.trim().trim_end_matches('/');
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

        let resp = self
            .auth_builder(self.client.post(&url).json(&body), &endpoint.api_key)
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Qdrant scroll failed: {e}")))?;
        if resp.status().as_u16() == 404 {
            return Ok(Vec::new());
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
        Ok(parsed
            .result
            .points
            .into_iter()
            .filter_map(|pt| pt.payload.as_ref().and_then(|p| payload_to_entry(palace_id, p)))
            .collect())
    }
}

#[async_trait]
impl MemoryStore for QdrantMemoryStore {
    async fn save(
        &self,
        entry: &MemoryEntry,
        embedding: Option<&[f32]>,
    ) -> AppResult<MemoryEntry> {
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

        let dim = embedding
            .filter(|v| !v.is_empty())
            .map(|v| v.len())
            .unwrap_or_else(|| endpoint.embedding_dim.max(1) as usize);
        self.ensure_collection(&endpoint, &collection, dim).await?;

        let point_id = entry_id_to_qdrant_point_id(&saved.id);
        let payload = json!({
            "entry_id": saved.id, "palace_id": saved.palace_id, "room": saved.room, "content": saved.content,
            "source": source_to_str(saved.source), "conversation_id": saved.conversation_id,
            "message_id": saved.message_id, "created_at": saved.created_at,
        });
        let points = format!("{}/collections/{collection}/points", endpoint.base_url.trim().trim_end_matches('/'));
        let vector = embedding.filter(|values| !values.is_empty());
        let existing = if vector.is_none() {
            let status = self.auth_builder(self.client.get(format!("{points}/{point_id}"))
                .query(&[("with_payload",false),("with_vector",false)]), &endpoint.api_key)
                .send().await.map_err(|err| AppError::Gateway(format!("Qdrant lookup failed: {err}")))?.status();
            match status.as_u16() {
                200 => true,
                404 => false,
                code => return Err(AppError::Gateway(format!("Qdrant lookup returned HTTP {code}"))),
            }
        } else { false };
        let request = if existing {
            self.client.put(format!("{points}/payload?wait=true")).json(&json!({"points":[point_id],"payload":payload}))
        } else {
            let values = match vector { Some(values) => json!(values), None => json!({}) };
            let point = json!({"id":point_id,"payload":payload,"vector":values});
            self.client.put(format!("{points}?wait=true")).json(&QdrantUpsertBody { points:vec![point] })
        };
        let resp=self.auth_builder(request,&endpoint.api_key).send().await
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
        query_vec: Option<&[f32]>,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if let Some(vec) = query_vec.filter(|v| !v.is_empty()) {
            let endpoint = (self.resolve_endpoint)(palace_id)?;
            let collection = qdrant_collection_name(palace_id)?;
            let base = endpoint.base_url.trim().trim_end_matches('/');
            let url = format!("{base}/collections/{collection}/points/search");
            let mut body = json!({
                "vector": vec,
                "limit": limit,
                "with_payload": true
            });
            if let Some(clean_room) = room.map(str::trim).filter(|r| !r.is_empty()) {
                body["filter"] = json!({
                    "must": [{ "key": "room", "match": { "value": clean_room } }]
                });
            }
            let resp = self
                .auth_builder(self.client.post(&url).json(&body), &endpoint.api_key)
                .send()
                .await
                .map_err(|e| AppError::Gateway(format!("Qdrant search failed: {e}")))?;
            if resp.status().as_u16() == 404 {
                return Ok(Vec::new());
            }
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let text = resp.text().await.unwrap_or_else(|_| String::new());
                return Err(AppError::Gateway(format!(
                    "Qdrant search returned HTTP {status}: {text}"
                )));
            }
            let parsed: QdrantSearchResponse = resp
                .json()
                .await
                .map_err(|e| AppError::Gateway(format!("Invalid Qdrant search JSON: {e}")))?;
            let hits = parsed
                .result
                .into_iter()
                .filter_map(|pt| {
                    let entry = pt.payload.as_ref().and_then(|p| payload_to_entry(palace_id, p))?;
                    let tokens = estimate_tokens(&entry.content) as usize;
                    Some(MemorySearchHit {
                        entry,
                        score: pt.score,
                        tokens,
                        vec: Vec::new(),
                    })
                })
                .collect();
            return Ok(hits);
        }

        // Keyword-only fallback via scroll + lexical overlap scoring
        let entries = self.scroll_entries(palace_id, room, 500).await?;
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
                    vec: Vec::new(),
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
        let mut entries = self.scroll_entries(palace_id, room, limit.max(200)).await?;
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
        let base = endpoint.base_url.trim().trim_end_matches('/');
        let url = format!("{base}/collections/{collection}/points/delete?wait=true");
        let point_id = entry_id_to_qdrant_point_id(entry_id);
        let resp = self
            .auth_builder(
                self.client.post(&url).json(&json!({ "points": [point_id] })),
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
            let base = endpoint.base_url.trim().trim_end_matches('/');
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
        self.scroll_entries(palace_id, None, 10_000).await
    }

    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize> {
        let mut count = 0usize;
        for item in entries {
            if item.content.trim().is_empty() {
                continue;
            }
            let mut copy = item.clone();
            copy.palace_id = palace_id.to_string();
            let _saved = self.save(&copy, None).await?;
            count += 1;
        }
        Ok(count)
    }

    async fn rebuild_index(&self, _palace_id: &str) -> AppResult<usize> {
        Err(AppError::InvalidInput("Qdrant manages its own indexes. Local index rebuild is available for SQLite palaces.".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Local Qdrant protocol peer: a real HTTP server on 127.0.0.1 speaking the
    // Qdrant REST API. `QdrantMemoryStore` reaches it over a real socket with
    // its production code unchanged (AGENTS.md protocol-peer exception).
    #[derive(Default)]
    struct QdrantPeerState {
        collections: HashMap<String, Vec<(String, Vec<f32>, Value)>>,
        seen_api_keys: Vec<String>,
    }

    async fn spawn_qdrant_peer(
        state: Arc<Mutex<QdrantPeerState>>,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind qdrant peer");
        let addr = listener.local_addr().expect("local addr");

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    let mut content_length: usize = 0;
                    let mut header_end: Option<usize> = None;

                    loop {
                        let Ok(n) = sock.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                let h_end = pos + 4;
                                header_end = Some(h_end);
                                let headers_str = String::from_utf8_lossy(&raw[..pos]);
                                for line in headers_str.lines() {
                                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                                        content_length = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                        if let Some(h_end) = header_end {
                            if raw.len() >= h_end + content_length {
                                break;
                            }
                        }
                    }

                    let Some(h_end) = header_end else {
                        return;
                    };
                    let header_str = String::from_utf8_lossy(&raw[..h_end - 4]).to_string();
                    let body_str = String::from_utf8_lossy(&raw[h_end..]).to_string();
                    let first_line = header_str.lines().next().unwrap_or("");
                    let parts: Vec<&str> = first_line.split_whitespace().collect();
                    if parts.len() < 2 {
                        return;
                    }
                    let method = parts[0];
                    let path_only = parts[1].split('?').next().unwrap_or(parts[1]);

                    for line in header_str.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("api-key") {
                                state.lock().unwrap().seen_api_keys.push(v.trim().to_string());
                            }
                        }
                    }

                    let (status, resp_body) = handle_qdrant_peer_request(
                        &state,
                        method,
                        path_only,
                        &body_str,
                    );
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _write_res = sock.write_all(response.as_bytes()).await;
                });
            }
        });

        addr
    }

    fn cosine(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        if na * nb <= 1e-8 { 0.0 } else { dot / (na * nb) }
    }

    fn matches_filter(payload: &Value, filter: Option<&Value>) -> bool {
        let Some(must) = filter.and_then(|f| f.get("must")).and_then(Value::as_array) else {
            return true;
        };
        for cond in must {
            let key = cond.get("key").and_then(Value::as_str).unwrap_or("");
            let expected = cond.get("match").and_then(|m| m.get("value"));
            if payload.get(key) != expected {
                return false;
            }
        }
        true
    }

    fn handle_qdrant_peer_request(
        state: &Arc<Mutex<QdrantPeerState>>,
        method: &str,
        path: &str,
        body: &str,
    ) -> (&'static str, String) {
        let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if segs.len() < 2 || segs[0] != "collections" {
            return ("404 Not Found", r#"{"status":"error"}"#.to_string());
        }
        let col = segs[1].to_string();
        let mut st = state.lock().unwrap();

        if segs.len() == 2 {
            return match method {
                "GET" => {
                    if st.collections.contains_key(&col) {
                        ("200 OK", r#"{"status":"ok","result":{}}"#.to_string())
                    } else {
                        ("404 Not Found", r#"{"status":"error"}"#.to_string())
                    }
                }
                "PUT" => {
                    st.collections.entry(col).or_default();
                    ("200 OK", r#"{"status":"ok","result":true}"#.to_string())
                }
                _ => ("405 Method Not Allowed", "{}".to_string()),
            };
        }

        let json_body: Value = serde_json::from_str(body).unwrap_or(Value::Null);

        if segs.len() == 3 && segs[2] == "points" && method == "PUT" {
            let points_store = st.collections.entry(col).or_default();
            if let Some(pts) = json_body.get("points").and_then(Value::as_array) {
                for pt in pts {
                    let id = pt.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    let vec: Vec<f32> = pt
                        .get("vector")
                        .and_then(Value::as_array)
                        .map(|arr| arr.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect())
                        .unwrap_or_default();
                    let payload = pt.get("payload").cloned().unwrap_or(Value::Null);
                    points_store.retain(|(existing_id, _, _)| existing_id != &id);
                    points_store.push((id, vec, payload));
                }
            }
            return ("200 OK", r#"{"status":"ok","result":{"status":"completed"}}"#.to_string());
        }

        if segs.len() == 4 && segs[2] == "points" && segs[3] == "search" && method == "POST" {
            let Some(points_store) = st.collections.get(&col) else {
                return ("404 Not Found", "{}".to_string());
            };
            let qvec: Vec<f32> = json_body
                .get("vector")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect())
                .unwrap_or_default();
            let filter = json_body.get("filter");
            let limit = json_body.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
            let mut scored: Vec<(f32, Value)> = points_store
                .iter()
                .filter(|(_, _, payload)| matches_filter(payload, filter))
                .map(|(_, vec, payload)| (cosine(&qvec, vec), payload.clone()))
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            scored.truncate(limit);
            let result: Vec<Value> = scored
                .into_iter()
                .map(|(score, payload)| json!({ "score": score, "payload": payload }))
                .collect();
            return ("200 OK", json!({ "result": result }).to_string());
        }

        if segs.len() == 4 && segs[2] == "points" && segs[3] == "scroll" && method == "POST" {
            let Some(points_store) = st.collections.get(&col) else {
                return ("404 Not Found", "{}".to_string());
            };
            let filter = json_body.get("filter");
            let limit = json_body.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
            let result_points: Vec<Value> = points_store
                .iter()
                .filter(|(_, _, payload)| matches_filter(payload, filter))
                .take(limit)
                .map(|(_, _, payload)| json!({ "payload": payload }))
                .collect();
            return ("200 OK", json!({ "result": { "points": result_points } }).to_string());
        }

        if segs.len() == 4 && segs[2] == "points" && segs[3] == "delete" && method == "POST" {
            let Some(points_store) = st.collections.get_mut(&col) else {
                return ("404 Not Found", "{}".to_string());
            };
            if let Some(ids) = json_body.get("points").and_then(Value::as_array) {
                let id_set: HashSet<String> = ids
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect();
                points_store.retain(|(id, _, _)| !id_set.contains(id));
            } else if let Some(filter) = json_body.get("filter") {
                points_store.retain(|(_, _, payload)| !matches_filter(payload, Some(filter)));
            }
            return ("200 OK", r#"{"status":"ok","result":{"status":"completed"}}"#.to_string());
        }

        ("404 Not Found", "{}".to_string())
    }

    #[tokio::test]
    async fn qdrant_peer_end_to_end_crud_isolation_export_import_and_auto_cascade() {
        let state = Arc::new(Mutex::new(QdrantPeerState::default()));
        let addr = spawn_qdrant_peer(Arc::clone(&state)).await;

        let store = QdrantMemoryStore::single(
            format!("http://{addr}"),
            Some(Secret::new("qdrant-key-42")),
            3,
        )
        .expect("create qdrant store");

        // Save to Palace A (AutoDistill + ExplicitUser) and Palace B (isolated collection)
        let auto_a = store
            .save(
                &MemoryEntry {
                    id: "m-auto".to_string(),
                    palace_id: "palace-alpha".to_string(),
                    room: "notes".to_string(),
                    content: "Temporary auto distill memory".to_string(),
                    source: MemorySource::AutoDistill,
                    conversation_id: Some("conv-99".to_string()),
                    message_id: Some("msg-1".to_string()),
                    created_at: "2026-12-01T00:00:00Z".to_string(),
                },
                Some(&[1.0, 0.0, 0.0]),
            )
            .await
            .expect("save auto_a");

        let explicit_a = store
            .save(
                &MemoryEntry {
                    id: "m-explicit".to_string(),
                    palace_id: "palace-alpha".to_string(),
                    room: "prefs".to_string(),
                    content: "Always use TypeScript strict mode".to_string(),
                    source: MemorySource::ExplicitUser,
                    conversation_id: Some("conv-99".to_string()),
                    message_id: Some("msg-2".to_string()),
                    created_at: "2026-12-01T00:01:00Z".to_string(),
                },
                Some(&[0.0, 1.0, 0.0]),
            )
            .await
            .expect("save explicit_a");

        store
            .save(
                &MemoryEntry {
                    id: "m-beta".to_string(),
                    palace_id: "palace-beta".to_string(),
                    room: "secrets".to_string(),
                    content: "Beta palace isolated note".to_string(),
                    source: MemorySource::ExplicitUser,
                    conversation_id: Some("conv-other".to_string()),
                    message_id: None,
                    created_at: "2026-12-01T00:02:00Z".to_string(),
                },
                Some(&[0.0, 0.0, 1.0]),
            )
            .await
            .expect("save beta");

        // Verify api-key header was forwarded
        assert!(state
            .lock()
            .unwrap()
            .seen_api_keys
            .iter()
            .any(|k| k == "qdrant-key-42"));

        // Verify collection isolation: searching palace-alpha never returns palace-beta
        let alpha_hits = store
            .search("palace-alpha", "TypeScript", Some(&[0.0, 1.0, 0.0]), Some("prefs"), 5)
            .await
            .expect("search alpha");
        assert_eq!(alpha_hits.len(), 1);
        assert_eq!(alpha_hits[0].entry.id, explicit_a.id);

        // Cascade delete auto_distill for conv-99: removes auto_a, preserves explicit_a!
        let touched = store
            .delete_auto_for_conversation("conv-99")
            .await
            .expect("delete_auto_for_conversation");
        assert!(touched >= 1);

        let after_cascade = store
            .list("palace-alpha", None, None, 20)
            .await
            .expect("list alpha after cascade");
        assert_eq!(after_cascade.len(), 1);
        assert_eq!(after_cascade[0].id, explicit_a.id);
        assert_ne!(after_cascade[0].id, auto_a.id);

        // Export & import into palace-gamma + delete single entry
        let exported = store.export_entries("palace-alpha").await.expect("export");
        assert_eq!(exported.len(), 1);
        let imported = store
            .import_entries("palace-gamma", &exported)
            .await
            .expect("import");
        assert_eq!(imported, 1);

        assert!(store
            .delete("palace-gamma", &explicit_a.id)
            .await
            .expect("delete"));
        let gamma_after = store.list("palace-gamma", None, None, 10).await.expect("list gamma");
        assert!(gamma_after.is_empty());
    }
}
