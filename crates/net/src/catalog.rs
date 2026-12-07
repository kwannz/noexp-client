//! 职责：解析 `/v1/models` 模型目录并维护非阻塞 SWR（Stale-While-Revalidate）内存缓存与可插拔持久化钩子。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest`、`tokio` 与标准库同步原语，网络 I/O 期间绝不持锁。
//! 核心不变量/约束：温态查询 `<1 ms` 无锁竞争返回且超期后后台异步刷新；冷缓存单飞合并且支持中途取消即刻断连；绝不臆测模型上下文窗口。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kernel::{
    published_context_window, published_reasoning_efforts, sha256_hex, AppError, AppResult,
    ErrorClass, GlobalConfig, ModelKind, ModelProviderConfig, ModelSpec, ReasoningEffort,
};
use serde::Deserialize;

pub const DEFAULT_CATALOG_SWR_TTL: Duration = Duration::from_secs(60);

/// Pluggable persistence hook allowing `app`/`store` to back the in-memory SWR catalog with SQLite.
pub trait CatalogPersistence: Send + Sync {
    fn load(&self, origin: &str, api_key_hash: &str) -> Option<Vec<ModelSpec>>;
    fn save(&self, origin: &str, api_key_hash: &str, models: &[ModelSpec]);
    fn clear(&self, _origin: &str, _api_key_hash: &str) {}
}

type CatalogPersist = (Arc<dyn CatalogPersistence>, Arc<[ModelSpec]>);

#[derive(Deserialize)]
struct Directory {
    data: Vec<Entry>,
}

/// Optional capability fields override the legacy published metadata. An explicit
/// null is authoritative; only an absent field may use the legacy publication.
#[derive(Deserialize)]
struct Entry {
    id: String,
    owned_by: Option<String>,
    display_name: Option<String>,
    #[serde(default, deserialize_with = "present_field")]
    context_window: Option<Option<u32>>,
    #[serde(default, deserialize_with = "present_field")]
    max_context_window: Option<Option<u32>>,
    #[serde(
        default,
        alias = "supported_reasoning_levels",
        deserialize_with = "present_field"
    )]
    supported_reasoning_efforts: Option<Option<Vec<DirectoryEffort>>>,
    #[serde(default, alias = "default_reasoning_level")]
    default_reasoning_effort: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum DirectoryEffort {
    Name(String),
    Descriptor { effort: String },
}

fn present_field<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[allow(clippy::redundant_closure)]
fn catalog_model(entry: Entry, kind: ModelKind) -> AppResult<ModelSpec> {
    let context_window = entry
        .context_window
        .or(entry.max_context_window)
        .unwrap_or_else(|| {
            if kind == ModelKind::Chat {
                published_context_window(&entry.id)
            } else {
                None
            }
        });
    if context_window == Some(0)
        || entry.max_context_window == Some(Some(0))
        || matches!((context_window, entry.max_context_window), (Some(context), Some(Some(max))) if context > max)
    {
        return Err(AppError::Gateway(
            "Invalid model directory context window".into(),
        ));
    }
    let mut supported_efforts = match (&entry.supported_reasoning_efforts, kind) {
        (_, ModelKind::Image) => vec![ReasoningEffort::Default],
        (None, _) => published_reasoning_efforts(&entry.id),
        (Some(_), _) => vec![ReasoningEffort::Default],
    };
    let mut unsupported_efforts = Vec::new();
    let mut parse_effort = |raw: &str| {
        let parsed = ReasoningEffort::ALL.into_iter().find(|e| e.as_str() == raw);
        if parsed.is_none() && !unsupported_efforts.iter().any(|e| e == raw) {
            unsupported_efforts.push(raw.to_string());
            tracing::warn!(model = %entry.id, effort = raw, "Gateway reasoning mode is not supported by this client");
        }
        parsed
    };
    if kind != ModelKind::Image {
        if let Some(Some(efforts)) = &entry.supported_reasoning_efforts {
            for raw in efforts {
                let (DirectoryEffort::Name(raw) | DirectoryEffort::Descriptor { effort: raw }) =
                    raw;
                if let Some(effort) = parse_effort(raw) {
                    if !supported_efforts.contains(&effort) {
                        supported_efforts.push(effort);
                    }
                }
            }
        }
    }
    let default_effort = if kind == ModelKind::Image {
        None
    } else {
        entry
            .default_reasoning_effort
            .as_deref()
            .and_then(&mut parse_effort)
    };
    if kind != ModelKind::Image
        && entry.supported_reasoning_efforts.is_some()
        && default_effort.is_some_and(|effort| !supported_efforts.contains(&effort))
    {
        return Err(AppError::Gateway(
            "Model directory default reasoning effort is not supported".into(),
        ));
    }
    Ok(ModelSpec {
        name: match entry.display_name {
            Some(name) if !name.trim().is_empty() => name,
            Some(_) | None => entry.id.clone(),
        },
        provider: entry.owned_by.unwrap_or_else(|| String::new()),
        provider_id: kernel::default_provider_id(),
        context_window,
        kind,
        is_estimated: context_window.is_none(),
        supported_efforts,
        default_effort,
        unsupported_efforts,
        id: entry.id,
    })
}

/// Reads one OpenAI-compatible `/models` directory.
async fn discover_source(
    client: &reqwest::Client,
    origin: &str,
    api_key: &str,
    label: &str,
) -> AppResult<Vec<ModelSpec>> {
    let mut request = client
        .get(format!("{origin}/models"))
        .header("Accept", "application/json");
    if !api_key.trim().is_empty() {
        request = request.bearer_auth(api_key.trim());
    }
    let response = request
        .send()
        .await
        .map_err(|_| AppError::Gateway(format!("Could not contact the {label} model directory")))?;
    let status = response.status();
    if !status.is_success() {
        let (code, class) = match status.as_u16() {
            401 | 403 => ("NET-401", ErrorClass::UserFixable),
            429 => ("NET-429", ErrorClass::Transient),
            400..=499 => ("NET-012", ErrorClass::UserFixable),
            _status => ("NET-012", ErrorClass::Transient),
        };
        return Err(AppError::coded(
            code,
            class,
            format!("{label} model directory returned HTTP {}", status.as_u16()),
        ));
    }
    let directory: Directory = response
        .json()
        .await
        .map_err(|_| AppError::Gateway(format!("Invalid {label} model directory response")))?;
    let models: Vec<ModelSpec> = directory
        .data
        .into_iter()
        .filter_map(|entry| {
            let kind = ModelKind::infer(&entry.id)?;
            Some((entry, kind))
        })
        .map(|(entry, kind)| catalog_model(entry, kind))
        .collect::<AppResult<_>>()?;
    if models.is_empty() {
        return Err(AppError::coded(
            "NET-099",
            ErrorClass::UserFixable,
            format!("The {label} model directory lists no supported model"),
        ));
    }
    Ok(models)
}

/// Reads the live NOEXP directory and returns its chat models in directory order.
pub(crate) async fn discover(
    client: &reqwest::Client,
    origin: &str,
    config: &GlobalConfig,
) -> AppResult<Vec<ModelSpec>> {
    discover_source(client, origin, &config.api_key, "NOEXP").await
}

/// Reads one external provider directory and returns its models with the mandatory
/// `<provider_id>/<upstream_model_id>` IDs and `provider_id` set.
pub(crate) async fn discover_provider(
    client: &reqwest::Client,
    provider: &ModelProviderConfig,
) -> AppResult<Vec<ModelSpec>> {
    let origin = provider.base_url.trim().trim_end_matches('/');
    let label = if provider.name.trim().is_empty() {
        provider.id.as_str()
    } else {
        provider.name.trim()
    };
    let mut models = discover_source(client, origin, &provider.api_key, label).await?;
    for model in &mut models {
        model.id = format!("{}/{}", provider.id, model.id);
        model.provider_id = provider.id.clone();
        model.provider = label.to_string();
    }
    Ok(models)
}

/// The chat model `model_id` among `models`, or `NET-100` naming it.
pub(crate) fn find(models: &[ModelSpec], model_id: &str) -> AppResult<ModelSpec> {
    let id = model_id.trim();
    models
        .iter()
        .find(|model| model.id == id)
        .cloned()
        .ok_or_else(|| {
            AppError::coded(
                "NET-100",
                ErrorClass::UserFixable,
                format!("{id} is not a chat model in the NOEXP model directory"),
            )
        })
}

struct CachedCatalogEntry {
    models: Arc<[ModelSpec]>,
    fetched_at: Instant,
}

struct CatalogCacheInner {
    entries: HashMap<String, CachedCatalogEntry>,
    cold_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    bg_refreshing: HashSet<String>,
    swr_ttl: Duration,
    persistence: Option<Arc<dyn CatalogPersistence>>,
}

#[derive(Clone)]
pub(crate) struct CatalogSwrCache {
    inner: Arc<Mutex<CatalogCacheInner>>,
}

impl Default for CatalogSwrCache {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSwrCache {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(CatalogCacheInner {
                entries: HashMap::new(),
                cold_locks: HashMap::new(),
                bg_refreshing: HashSet::new(),
                swr_ttl: DEFAULT_CATALOG_SWR_TTL,
                persistence: None,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, CatalogCacheInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_persistence(&self, persistence: Arc<dyn CatalogPersistence>) {
        self.lock().persistence = Some(persistence);
    }

    pub(crate) fn set_swr_ttl(&self, ttl: Duration) {
        self.lock().swr_ttl = ttl;
    }

    fn timeout_err(timeout: Duration) -> AppError {
        AppError::Gateway(format!(
            "Gateway first-byte timeout after {}ms while verifying model availability",
            timeout.as_millis()
        ))
    }

    fn spawn_background_revalidate(
        &self,
        cache_key: String,
        origin: String,
        api_key_hash: String,
        client: reqwest::Client,
        config: GlobalConfig,
        timeout: Duration,
    ) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            self.lock().bg_refreshing.remove(&cache_key);
            return;
        };
        let cache = self.clone();
        handle.spawn(async move {
            let res = tokio::time::timeout(timeout, discover(&client, &origin, &config)).await;
            let mut persist_to_save: Option<CatalogPersist> = None;
            {
                let mut g = cache.lock();
                g.bg_refreshing.remove(&cache_key);
                if let Ok(Ok(fresh)) = res {
                    let arc: Arc<[ModelSpec]> = Arc::from(fresh);
                    g.entries.insert(
                        cache_key,
                        CachedCatalogEntry {
                            models: Arc::clone(&arc),
                            fetched_at: Instant::now(),
                        },
                    );
                    if let Some(ref p) = g.persistence {
                        persist_to_save = Some((Arc::clone(p), arc));
                    }
                }
            }
            if let Some((p, arc)) = persist_to_save {
                p.save(&origin, &api_key_hash, &arc);
            }
        });
    }

    pub(crate) async fn directory(
        &self,
        client: &reqwest::Client,
        origin: &str,
        config: &GlobalConfig,
        refresh: bool,
        timeout: Duration,
    ) -> AppResult<Arc<[ModelSpec]>> {
        let api_key_hash = sha256_hex(config.api_key.trim().as_bytes());
        let cache_key = format!("{origin} {api_key_hash}");

        if refresh {
            let fetched = tokio::time::timeout(timeout, discover(client, origin, config))
                .await
                .map_err(|_| Self::timeout_err(timeout))?;
            return match fetched {
                Ok(models) => {
                    let arc: Arc<[ModelSpec]> = Arc::from(models);
                    let persistence = {
                        let mut g = self.lock();
                        g.entries.insert(
                            cache_key,
                            CachedCatalogEntry {
                                models: Arc::clone(&arc),
                                fetched_at: Instant::now(),
                            },
                        );
                        g.persistence.clone()
                    };
                    if let Some(p) = persistence {
                        p.save(origin, &api_key_hash, &arc);
                    }
                    Ok(arc)
                }
                Err(err) => {
                    let persistence = {
                        let mut g = self.lock();
                        g.entries.remove(&cache_key);
                        g.persistence.clone()
                    };
                    if let Some(p) = persistence {
                        p.clear(origin, &api_key_hash);
                    }
                    Err(err)
                }
            };
        }

        let persistence = {
            let mut g = self.lock();
            if let Some(entry) = g.entries.get(&cache_key) {
                let arc = Arc::clone(&entry.models);
                let is_stale = entry.fetched_at.elapsed() >= g.swr_ttl;
                let spawn_bg = is_stale && g.bg_refreshing.insert(cache_key.clone());
                drop(g);
                if spawn_bg {
                    self.spawn_background_revalidate(
                        cache_key,
                        origin.to_owned(),
                        api_key_hash,
                        client.clone(),
                        config.clone(),
                        timeout,
                    );
                }
                return Ok(arc);
            }
            g.persistence.clone()
        };

        if let Some(p) = persistence {
            if let Some(persisted) = p.load(origin, &api_key_hash).filter(|v| !v.is_empty()) {
                let arc: Arc<[ModelSpec]> = Arc::from(persisted);
                let spawn_bg = {
                    let mut g = self.lock();
                    let stale_at = Instant::now()
                        .checked_sub(g.swr_ttl)
                        .unwrap_or_else(Instant::now);
                    g.entries
                        .entry(cache_key.clone())
                        .or_insert_with(|| CachedCatalogEntry {
                            models: Arc::clone(&arc),
                            fetched_at: stale_at,
                        });
                    g.bg_refreshing.insert(cache_key.clone())
                };
                if spawn_bg {
                    self.spawn_background_revalidate(
                        cache_key,
                        origin.to_owned(),
                        api_key_hash,
                        client.clone(),
                        config.clone(),
                        timeout,
                    );
                }
                return Ok(arc);
            }
        }

        let deadline = tokio::time::Instant::now() + timeout;
        let cold_lock = {
            let mut g = self.lock();
            Arc::clone(
                g.cold_locks
                    .entry(cache_key.clone())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let _flight = tokio::time::timeout_at(deadline, cold_lock.lock())
            .await
            .map_err(|_| Self::timeout_err(timeout))?;

        if let Some(hit) = self
            .lock()
            .entries
            .get(&cache_key)
            .map(|e| Arc::clone(&e.models))
        {
            return Ok(hit);
        }

        let models = tokio::time::timeout_at(deadline, discover(client, origin, config))
            .await
            .map_err(|_| Self::timeout_err(timeout))??;
        let arc: Arc<[ModelSpec]> = Arc::from(models);
        let persistence = {
            let mut g = self.lock();
            g.entries.insert(
                cache_key.clone(),
                CachedCatalogEntry {
                    models: Arc::clone(&arc),
                    fetched_at: Instant::now(),
                },
            );
            if g.cold_locks
                .get(&cache_key)
                .is_some_and(|lk| Arc::strong_count(lk) <= 2)
            {
                g.cold_locks.remove(&cache_key);
            }
            g.persistence.clone()
        };
        if let Some(p) = persistence {
            p.save(origin, &api_key_hash, &arc);
        }
        Ok(arc)
    }

    pub(crate) async fn provider_directory(
        &self,
        client: &reqwest::Client,
        provider: &ModelProviderConfig,
        refresh: bool,
        timeout: Duration,
    ) -> AppResult<Arc<[ModelSpec]>> {
        let origin = provider.base_url.trim().trim_end_matches('/');
        let api_key_hash = sha256_hex(provider.api_key.trim().as_bytes());
        let cache_key = format!("provider:{} {origin} {api_key_hash}", provider.id);

        if !refresh {
            let persistence = {
                let g = self.lock();
                if let Some(entry) = g.entries.get(&cache_key) {
                    return Ok(Arc::clone(&entry.models));
                }
                g.persistence.clone()
            };
            if let Some(p) = persistence {
                if let Some(persisted) = p.load(origin, &api_key_hash).filter(|v| !v.is_empty()) {
                    let arc: Arc<[ModelSpec]> = Arc::from(persisted);
                    self.lock().entries.insert(
                        cache_key,
                        CachedCatalogEntry {
                            models: Arc::clone(&arc),
                            fetched_at: Instant::now(),
                        },
                    );
                    return Ok(arc);
                }
            }
        }

        let deadline = tokio::time::Instant::now() + timeout;
        let models = tokio::time::timeout_at(deadline, discover_provider(client, provider))
            .await
            .map_err(|_| {
                AppError::Gateway(format!(
                    "Provider '{}' directory timed out after {}ms",
                    provider.id,
                    timeout.as_millis()
                ))
            })??;
        let arc: Arc<[ModelSpec]> = Arc::from(models);
        let persistence = {
            let mut g = self.lock();
            g.entries.insert(
                cache_key,
                CachedCatalogEntry {
                    models: Arc::clone(&arc),
                    fetched_at: Instant::now(),
                },
            );
            g.persistence.clone()
        };
        if let Some(p) = persistence {
            p.save(origin, &api_key_hash, &arc);
        }
        Ok(arc)
    }
}
