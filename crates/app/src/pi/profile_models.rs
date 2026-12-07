//! 职责：为受控 `pi` agent profile 生成按供应商分组的 `models.json`，并把每个模型映射到唯一本地代理 provider。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `kernel` 的模型路由/窗口规则与 `store` 的目录缓存，不发起网络请求。
//! 核心不变量：NOEXP 使用 `noexp`，外部供应商使用 `noexp-p-<id>`；所有 provider 指向同一 `proxy_base_url`，`apiKey` 恒为 `closure-managed`。

use std::collections::{BTreeMap, BTreeSet};

use kernel::{
    published_context_window, resolve_model_target, AppResult, GlobalConfig, ModelSpec,
    BUILTIN_DEEPSEEK_PROVIDER_ID, DEFAULT_MODEL_ID, NOEXP_PROVIDER_ID,
};
use serde_json::{json, Value};
use store::SqliteStore;

use super::config::PI_PROVIDER_ID;

const DEFAULT_CONTEXT_WINDOW: u32 = 200_000;
const LARGE_CONTEXT_MAX_TOKENS: u32 = 64_000;
const DEFAULT_MAX_TOKENS: u32 = 16_384;

pub(super) struct ProfileModels {
    pub(super) models_json: Value,
    pub(super) default_provider: String,
    pub(super) default_model: String,
    pub(super) fingerprint: String,
}

#[derive(Debug, Clone, Default)]
struct ProviderModels {
    name: String,
    models: BTreeMap<String, u32>,
}

/// The non-conflicting `pi` provider ID for a kernel provider ID.
pub(crate) fn pi_provider_key(provider_id: &str) -> String {
    if provider_id == NOEXP_PROVIDER_ID {
        PI_PROVIDER_ID.to_string()
    } else {
        format!("noexp-p-{provider_id}")
    }
}

pub(super) fn build_profile_models(
    store: &SqliteStore,
    config: &GlobalConfig,
    proxy_base_url: &str,
    extra_model_ids: &[&str],
    instructions: Option<&str>,
) -> AppResult<ProfileModels> {
    let mut providers = BTreeMap::new();
    providers.insert(
        PI_PROVIDER_ID.to_string(),
        ProviderModels {
            name: "NOEXP Gateway Proxy".to_string(),
            models: BTreeMap::new(),
        },
    );
    for provider in config.providers.iter().filter(|provider| provider.enabled) {
        providers
            .entry(pi_provider_key(&provider.id))
            .or_insert_with(|| ProviderModels {
                name: provider_name(&provider.id, &provider.name),
                models: BTreeMap::new(),
            });
    }

    if let Ok(models) = store.load_model_catalog_cache() {
        for model in models {
            insert_spec(&mut providers, config, &model);
        }
    }
    for provider in config.providers.iter().filter(|provider| provider.enabled) {
        if let Ok(models) = store.load_provider_catalog_cache(&provider.id) {
            for model in models {
                let upstream = model
                    .id
                    .strip_prefix(&format!("{}/", provider.id))
                    .unwrap_or(&model.id)
                    .to_string();
                let window = model
                    .context_window
                    .or_else(|| published_context_window(&upstream))
                    .unwrap_or(DEFAULT_CONTEXT_WINDOW);
                insert_model(&mut providers, &provider.id, &upstream, window);
            }
        }
    }

    let mut requested = BTreeSet::new();
    requested.insert(DEFAULT_MODEL_ID.to_string());
    if !config.default_model.trim().is_empty() {
        requested.insert(config.default_model.trim().to_string());
    }
    for extra in extra_model_ids {
        if !extra.trim().is_empty() {
            requested.insert(extra.trim().to_string());
        }
    }
    for model_id in requested {
        let target = resolve_model_target(config, &model_id);
        let enabled = target.provider_id == NOEXP_PROVIDER_ID
            || config
                .providers
                .iter()
                .any(|provider| provider.id == target.provider_id && provider.enabled);
        if !enabled {
            continue;
        }
        ensure_provider(&mut providers, config, &target.provider_id);
        let window =
            published_context_window(&target.upstream_model_id).unwrap_or(DEFAULT_CONTEXT_WINDOW);
        insert_model(
            &mut providers,
            &target.provider_id,
            &target.upstream_model_id,
            window,
        );
    }

    let default_target = resolve_model_target(
        config,
        if config.default_model.trim().is_empty() {
            DEFAULT_MODEL_ID
        } else {
            config.default_model.trim()
        },
    );
    ensure_provider(&mut providers, config, &default_target.provider_id);
    let default_provider = pi_provider_key(&default_target.provider_id);
    let default_model = default_target.upstream_model_id.clone();
    if !providers.contains_key(&default_provider) {
        providers.insert(
            default_provider.clone(),
            ProviderModels {
                name: provider_name(&default_target.provider_id, ""),
                models: BTreeMap::new(),
            },
        );
    }
    providers
        .entry(default_provider.clone())
        .or_default()
        .models
        .entry(default_model.clone())
        .or_insert_with(|| {
            published_context_window(&default_model).unwrap_or(DEFAULT_CONTEXT_WINDOW)
        });

    let mut provider_json = serde_json::Map::new();
    for (key, provider) in &providers {
        let models: Vec<Value> = provider
            .models
            .iter()
            .map(|(upstream, window)| {
                let max_tokens = if *window >= 400_000 {
                    LARGE_CONTEXT_MAX_TOKENS
                } else {
                    DEFAULT_MAX_TOKENS
                };
                let mut model = json!({
                    "id": upstream,
                    "name": upstream,
                    "reasoning": true,
                    "thinkingLevelMap": {
                        "minimal": "minimal",
                        "low": "low",
                        "medium": "medium",
                        "high": "high",
                        "xhigh": "xhigh",
                        "max": "max"
                    },
                    "input": ["text", "image"],
                    "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0 },
                    "contextWindow": window,
                    "maxTokens": max_tokens
                });
                if let Some(instructions) = instructions {
                    model["samplingParams"] = json!({ "instructions": instructions });
                }
                model
            })
            .collect();
        provider_json.insert(
            key.clone(),
            json!({
                "name": provider.name,
                "baseUrl": proxy_base_url,
                "api": "openai-responses",
                "apiKey": "closure-managed",
                "compat": {
                    "supportsDeveloperRole": false,
                    "supportsStrictMode": false,
                    "supportsMaxOutputTokens": false,
                    "supportsLongCacheRetention": false,
                    "supportsExplicitPromptCacheMode": false
                },
                "models": models
            }),
        );
    }
    let models_json = json!({ "providers": Value::Object(provider_json) });
    let fingerprint = format!(
        "default_provider={default_provider}\ndefault_model={default_model}\nproviders={providers:?}",
    );
    Ok(ProfileModels {
        models_json,
        default_provider,
        default_model,
        fingerprint,
    })
}

fn provider_name(provider_id: &str, configured: &str) -> String {
    let configured = configured.trim();
    if !configured.is_empty() {
        configured.to_string()
    } else if provider_id == BUILTIN_DEEPSEEK_PROVIDER_ID {
        "DeepSeek".to_string()
    } else {
        provider_id.to_string()
    }
}

fn ensure_provider(
    providers: &mut BTreeMap<String, ProviderModels>,
    config: &GlobalConfig,
    provider_id: &str,
) {
    let key = pi_provider_key(provider_id);
    providers.entry(key).or_insert_with(|| ProviderModels {
        name: config
            .providers
            .iter()
            .find(|provider| provider.id == provider_id)
            .map(|provider| provider_name(&provider.id, &provider.name))
            .unwrap_or_else(|| provider_name(provider_id, "")),
        models: BTreeMap::new(),
    });
}

fn insert_spec(
    providers: &mut BTreeMap<String, ProviderModels>,
    config: &GlobalConfig,
    model: &ModelSpec,
) {
    let target = resolve_model_target(config, &model.id);
    let window = model
        .context_window
        .or_else(|| published_context_window(&target.upstream_model_id))
        .unwrap_or(DEFAULT_CONTEXT_WINDOW);
    ensure_provider(providers, config, &target.provider_id);
    insert_model(
        providers,
        &target.provider_id,
        &target.upstream_model_id,
        window,
    );
}

fn insert_model(
    providers: &mut BTreeMap<String, ProviderModels>,
    provider_id: &str,
    upstream_model_id: &str,
    window: u32,
) {
    if upstream_model_id.trim().is_empty() {
        return;
    }
    let key = pi_provider_key(provider_id);
    providers
        .entry(key)
        .or_insert_with(|| ProviderModels {
            name: provider_name(provider_id, ""),
            models: BTreeMap::new(),
        })
        .models
        .entry(upstream_model_id.trim().to_string())
        .or_insert(window.max(4_096));
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{ModelKind, ModelProviderConfig, ProviderApiKind};

    fn provider() -> ModelProviderConfig {
        ModelProviderConfig {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        }
    }

    fn spec(id: &str) -> ModelSpec {
        ModelSpec {
            id: id.into(),
            name: id.into(),
            provider: "DeepSeek".into(),
            provider_id: "deepseek".into(),
            context_window: Some(128_000),
            kind: ModelKind::Chat,
            is_estimated: false,
            supported_efforts: Vec::new(),
            default_effort: None,
            unsupported_efforts: Vec::new(),
        }
    }

    #[test]
    fn provider_models_are_prefixed_without_colliding_with_builtin_deepseek() {
        let store = SqliteStore::open_in_memory().expect("store");
        crate::pi::credentials::seed_provider_for_tests(&store, &provider()).expect("provider");
        store
            .save_provider_catalog_cache("deepseek", &[spec("deepseek/deepseek-chat")])
            .expect("catalog");
        let mut config = GlobalConfig::default();
        config.providers = vec![provider()];
        config.default_model = "deepseek/deepseek-chat".into();
        let profile = build_profile_models(
            &store,
            &config,
            "http://127.0.0.1:4242/v1",
            &["deepseek/deepseek-chat"],
            None,
        )
        .expect("profile");
        assert_eq!(profile.default_provider, "noexp-p-deepseek");
        assert_eq!(profile.default_model, "deepseek-chat");
        assert!(profile.models_json["providers"].get("deepseek").is_none());
        let provider = &profile.models_json["providers"]["noexp-p-deepseek"];
        assert_eq!(provider["api"], "openai-responses");
        assert_eq!(provider["apiKey"], "closure-managed");
        assert_eq!(provider["baseUrl"], "http://127.0.0.1:4242/v1");
        assert_eq!(provider["models"][0]["id"], "deepseek-chat");
        assert!(profile.models_json["providers"]["noexp"].is_object());
    }

    #[test]
    fn noexp_provider_is_always_present_and_models_are_split_by_provider() {
        let store = SqliteStore::open_in_memory().expect("store");
        let mut config = GlobalConfig::default();
        config.providers = vec![provider()];
        let profile = build_profile_models(
            &store,
            &config,
            "http://127.0.0.1:4242/v1",
            &["gpt-6.1-terra", "deepseek/deepseek-reasoner"],
            None,
        )
        .expect("profile");
        assert!(profile.models_json["providers"]["noexp"]["models"]
            .as_array()
            .expect("noexp models")
            .iter()
            .any(|model| model["id"] == "gpt-6.1-terra"));
        assert!(
            profile.models_json["providers"]["noexp-p-deepseek"]["models"]
                .as_array()
                .expect("deepseek models")
                .iter()
                .any(|model| model["id"] == "deepseek-reasoner")
        );
    }
}
