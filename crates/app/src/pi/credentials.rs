//! 职责：实现 `kernel::CredentialProvider`，在 Rust 内存中安全桥接钥匙串/本地秘密存储与 OAuth 账户刷新，供 `net::PiGatewayProxy` 调用。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `store::SqliteStore`、`crate::account::AccountService` 与 `kernel`，绝不向子进程环境或日志暴露原始密钥。
//! 核心不变量/约束：原始 `api_key` 仅封装为 `kernel::Secret` 驻留 Rust 进程内存；仅在已保存网关登录态时触发单次串行 OAuth 刷新。

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use kernel::pi::GatewayCredentials;
use kernel::{AppResult, CredentialProvider, Secret};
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
