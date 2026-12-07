//! 职责：实现 `kernel::CredentialProvider`，在 Rust 内存中安全桥接钥匙串/本地秘密存储与 OAuth 账户刷新，供 `net::PiGatewayProxy` 调用。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `store::SqliteStore`、`crate::account::AccountService` 与 `kernel`，绝不向子进程环境或日志暴露原始密钥。
//! 核心不变量/约束：原始 `api_key` 仅封装为 `kernel::Secret` 驻留 Rust 进程内存；仅在已保存网关登录态时触发单次串行 OAuth 刷新。

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use kernel::pi::GatewayCredentials;
use kernel::{
    AppError, AppResult, CredentialProvider, ErrorClass, GatewayTransport, GlobalConfig, Secret,
    NOEXP_PROVIDER_ID,
};
use store::SqliteStore;

use crate::account::AccountService;

/// Application-layer `CredentialProvider` feeding `net::PiGatewayProxy` without coupling `net` to `store`.
pub struct AppCredentialProvider {
    store: Arc<SqliteStore>,
    account: Arc<AccountService>,
}

impl AppCredentialProvider {
    pub(crate) fn new(store: Arc<SqliteStore>, account: Arc<AccountService>) -> Self {
        Self { store, account }
    }
}

/// Attaches origin-scoped provider keys to an in-memory config before catalog/diagnose reads.
/// The keys are never persisted in the config; callers drop the clone after the request.
pub(crate) fn attach_provider_keys(
    store: &SqliteStore,
    config: &mut GlobalConfig,
) -> AppResult<()> {
    for provider in &mut config.providers {
        if !provider.enabled || !provider.api_key.trim().is_empty() {
            continue;
        }
        let origin = store::normalize_origin(&provider.base_url)?;
        if let Some(key) = store.get_api_key_for_origin(&origin)? {
            if !key.trim().is_empty() {
                provider.api_key = key;
                provider.has_api_key = true;
            }
        }
    }
    Ok(())
}

impl CredentialProvider for AppCredentialProvider {
    fn resolve_gateway_credentials<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let store = Arc::clone(&self.store);
            let cfg = tokio::task::spawn_blocking(move || store.get_config())
                .await
                .map_err(|err| {
                    kernel::AppError::Internal(format!("Credential lookup task failed: {err}"))
                })??;
            Ok(GatewayCredentials {
                base_url: cfg.gateway_base_url,
                api_key: Secret::new(cfg.api_key),
                transport: cfg.gateway_transport,
                extra_headers: Vec::new(),
            })
        })
    }

    fn resolve_provider_credentials<'life0, 'life1, 'async_trait>(
        &'life0 self,
        provider_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let provider_id = provider_id.to_string();
        Box::pin(async move {
            if provider_id == NOEXP_PROVIDER_ID {
                return self.resolve_gateway_credentials().await;
            }
            let store = Arc::clone(&self.store);
            let credentials =
                tokio::task::spawn_blocking(move || -> AppResult<GatewayCredentials> {
                    let config = store.get_config()?;
                    let provider = config
                        .providers
                        .into_iter()
                        .find(|provider| provider.id == provider_id)
                        .ok_or_else(|| {
                            AppError::coded(
                                "CFG-013",
                                ErrorClass::UserFixable,
                                format!("Provider '{provider_id}' is not configured"),
                            )
                        })?;
                    if !provider.enabled {
                        return Err(AppError::coded(
                            "CFG-019",
                            ErrorClass::UserFixable,
                            format!("Provider '{provider_id}' is disabled"),
                        ));
                    }
                    let origin = store::normalize_origin(&provider.base_url)?;
                    let api_key = store
                        .get_api_key_for_origin(&origin)?
                        .filter(|key| !key.trim().is_empty())
                        .ok_or_else(|| {
                            AppError::coded(
                                "CFG-014",
                                ErrorClass::UserFixable,
                                format!("Save an API key for provider '{provider_id}'"),
                            )
                        })?;
                    Ok(GatewayCredentials {
                        base_url: kernel::normalize_provider_base_url(&provider.base_url)?,
                        api_key: Secret::new(api_key),
                        transport: GatewayTransport::Http,
                        extra_headers: Vec::new(),
                    })
                })
                .await
                .map_err(|err| {
                    AppError::Internal(format!("Provider credential lookup task failed: {err}"))
                })??;
            Ok(credentials)
        })
    }

    fn refresh_oauth_if_needed<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<bool>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let store_check = Arc::clone(&self.store);
            let has_sign_in = tokio::task::spawn_blocking(move || {
                store_check.gateway_sign_in().map(|s| s.is_some())
            })
            .await
            .map_err(|err| {
                kernel::AppError::Internal(format!("Sign-in check task failed: {err}"))
            })??;
            if !has_sign_in {
                return Ok(false);
            }
            self.account.setup(Arc::clone(&self.store), "noexp").await?;
            Ok(true)
        })
    }
}

#[cfg(test)]
pub(crate) fn seed_provider_for_tests(
    store: &SqliteStore,
    provider: &kernel::ModelProviderConfig,
) -> AppResult<()> {
    store.record_model_directory(&[kernel::DEFAULT_MODEL_ID.to_string()])?;
    let _ = store.save_config(&GlobalConfig {
        providers: vec![provider.clone()],
        ..GlobalConfig::default()
    })?;
    Ok(())
}
