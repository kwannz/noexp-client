//! 职责：验证 `AppContext` 的多模型供应商配置脱敏、停用拦截、`CFG-012` 冲突及目录缓存合并属性。
//! 边界与依赖：归属 `crates/app` 单元测试模块，通过 `#[path]` 挂载在 `dispatch_tests.rs`，仅使用内存存储与 `proptest` 运行器。
//! 核心不变量/约束：禁用供应商绝不解析出明文密钥；重复 origin 或撞槽主网关统一返回 `CFG-012`。

use std::sync::Arc;

use kernel::{CredentialProvider, ModelProviderConfig, ModelSpec, ProviderApiKind};

use crate::wiring::AppContext;

#[test]
fn provider_config_roundtrip_strips_keys_enforces_disabled_and_rejects_duplicate_origins() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("open in-memory app context");
        let mut config = ctx.get_config().expect("get config");
        config.providers = vec![ModelProviderConfig {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: "DUMMY_DISPATCH_SENTINEL".into(),
            has_api_key: false,
        }];

        let saved = ctx.save_config(&config).expect("save provider config");
        assert_eq!(saved.providers.len(), 1);
        assert!(saved.providers[0].api_key.is_empty());
        assert!(saved.providers[0].has_api_key);

        let credentials =
            crate::pi::AppCredentialProvider::new(Arc::clone(&ctx.store), Arc::clone(&ctx.account));
        let resolved = credentials
            .resolve_provider_credentials("deepseek")
            .await
            .expect("resolve provider credentials");
        assert_eq!(resolved.base_url, kernel::DEFAULT_DEEPSEEK_BASE_URL);
        assert_eq!(resolved.api_key.expose(), "DUMMY_DISPATCH_SENTINEL");
        assert_eq!(resolved.transport, kernel::GatewayTransport::Http);

        // Disabling the provider must block credential resolution fail-closed (CFG-019).
        let mut disabled = saved.clone();
        disabled.providers[0].enabled = false;
        ctx.save_config(&disabled).expect("save disabled provider");
        let disabled_err = credentials
            .resolve_provider_credentials("deepseek")
            .await
            .expect_err("disabled provider must not resolve credentials");
        assert_eq!(disabled_err.code(), "CFG-019");

        let mut duplicate = saved;
        duplicate.providers.push(ModelProviderConfig {
            id: "other".into(),
            name: "Other".into(),
            base_url: "https://api.deepseek.com/v2".into(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        });
        let error = ctx
            .save_config(&duplicate)
            .expect_err("duplicate provider origin must be refused");
        assert_eq!(error.code(), "CFG-012");
    });
}

#[test]
fn prop_merge_cached_provider_models_respects_enabled_key_and_live_precedence() {
    use proptest::prelude::*;
    let mut runner =
        proptest::test_runner::TestRunner::new(proptest::test_runner::Config::with_cases(32));
    let strategy = (any::<bool>(), any::<bool>(), any::<bool>());
    runner
        .run(&strategy, |(enabled, has_key, live_has_provider)| {
            let ctx = AppContext::open_in_memory().expect("open in-memory app context");
            let mut config = ctx.get_config().expect("get config");
            config.providers = vec![ModelProviderConfig {
                id: "deepseek".into(),
                name: "DeepSeek".into(),
                base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
                api_kind: ProviderApiKind::OpenAiCompletions,
                enabled,
                api_key: if has_key {
                    "DUMMY_PROP_KEY".into()
                } else {
                    String::new()
                },
                has_api_key: has_key,
            }];
            let saved = ctx.save_config(&config).expect("save config");
            let cached_spec = ModelSpec {
                id: "deepseek/deepseek-chat".into(),
                name: "DeepSeek Chat".into(),
                provider: "DeepSeek".into(),
                provider_id: "deepseek".into(),
                context_window: Some(128_000),
                kind: kernel::ModelKind::Chat,
                is_estimated: false,
                supported_efforts: Vec::new(),
                default_effort: None,
                unsupported_efforts: Vec::new(),
            };
            ctx.store
                .save_provider_catalog_cache("deepseek", &[cached_spec])
                .expect("seed provider cache");

            let mut live = if live_has_provider {
                vec![ModelSpec {
                    id: "deepseek/deepseek-reasoner".into(),
                    name: "DeepSeek Reasoner".into(),
                    provider: "DeepSeek".into(),
                    provider_id: "deepseek".into(),
                    context_window: Some(128_000),
                    kind: kernel::ModelKind::Chat,
                    is_estimated: false,
                    supported_efforts: Vec::new(),
                    default_effort: None,
                    unsupported_efforts: Vec::new(),
                }]
            } else {
                Vec::new()
            };
            ctx.merge_cached_provider_models(&saved, &mut live);

            let expect_cached = enabled && has_key && !live_has_provider;
            if live.iter().any(|m| m.id == "deepseek/deepseek-chat") != expect_cached {
                return Err(TestCaseError::fail(format!(
                    "expected cached={expect_cached} for enabled={enabled} has_key={has_key} live={live_has_provider}"
                )));
            }
            if live.iter().any(|m| m.id == "deepseek/deepseek-reasoner") != live_has_provider {
                return Err(TestCaseError::fail(
                    "live provider model precedence mismatch",
                ));
            }
            Ok(())
        })
        .expect("proptest merge_cached_provider_models");
}
