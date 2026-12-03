//! Serialized account operations: one rotating refresh token may be consumed at a time.
//! A refresh removes the old persisted token before sending it. An interrupted exchange can
//! therefore never replay that token after a restart and revoke the entire gateway grant.
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::{
    AccountSummary, AppError, AppResult, ErrorClass, Secret, ACCOUNT_SAVE_FAILED,
    ACCOUNT_SIGN_IN_REQUIRED,
};
use net::account::{OAuthEndpoints, TokenSet};
use store::{GatewaySignIn, SqliteStore};

use super::dto::SignOutResult;
use super::service::AccountService;

#[derive(Default)]
pub(super) struct AuthState {
    access: Option<(Secret, Instant)>,
    endpoints: Option<OAuthEndpoints>,
}

impl AuthState {
    pub(super) fn clear(&mut self) {
        self.access = None;
        self.endpoints = None;
    }
    pub(super) fn install(&mut self, endpoints: OAuthEndpoints, tokens: &TokenSet) {
        self.endpoints = Some(endpoints);
        self.access = Some((
            tokens.access_token.clone(),
            Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(30)),
        ));
    }
}

pub(super) fn sign_in_required() -> AppError {
    AppError::coded(
        ACCOUNT_SIGN_IN_REQUIRED,
        ErrorClass::UserFixable,
        "Sign in to NOEXP again",
    )
}

pub(super) fn save_failed(cause: &str) -> AppError {
    tracing::error!(
        code = ACCOUNT_SAVE_FAILED,
        cause,
        "The account credential update could not be saved"
    );
    AppError::coded(
        ACCOUNT_SAVE_FAILED,
        ErrorClass::UserFixable,
        "The account credentials could not be saved; check local storage and sign in again",
    )
}

/// A credential write (clear, save sign-in, save App Key); any failure is ACC-037.
pub(super) async fn stored<T: Send + 'static>(
    operation: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| save_failed("storage task stopped"))?
        .map_err(|error| save_failed(error.code()))
}

/// A credential read. The store's own error (e.g. STO-026, unreadable entry) is returned as
/// is: it is not a failed save, and signing in again cannot repair it.
pub(super) async fn read_stored<T: Send + 'static>(
    operation: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| AppError::Internal("The account storage read stopped unexpectedly".into()))?
}

async fn keep_running<T: Send + 'static>(
    operation: impl Future<Output = AppResult<T>> + Send + 'static,
) -> AppResult<T> {
    // Dropping an HTTP request drops its JoinHandle, not this task. Its auth lock stays held
    // until non-cancellable keychain/file writes complete, so sign-out cannot be undone later.
    tokio::spawn(operation).await.map_err(|_| {
        AppError::coded(
            "ACC-036",
            ErrorClass::Bug,
            "The account operation stopped unexpectedly; check account status before retrying",
        )
    })?
}

impl AccountService {
    async fn access(
        &self,
        state: &mut AuthState,
        store: Arc<SqliteStore>,
        force: bool,
    ) -> AppResult<Secret> {
        if !force {
            if let Some((token, expiry)) = &state.access {
                if *expiry > Instant::now() {
                    return Ok(token.clone());
                }
            }
        }
        state.access = None;
        let read = Arc::clone(&store);
        let saved = read_stored(move || read.gateway_sign_in())
            .await?
            .ok_or_else(sign_in_required)?;
        let endpoints = match &state.endpoints {
            Some(value) => value.clone(),
            None => self.client.discover().await?,
        };
        // Consume our persisted copy before the network request, not after a response whose
        // delivery might be interrupted. On any uncertain result the user must sign in again.
        let clear = Arc::clone(&store);
        stored(move || clear.clear_gateway_account(false)).await?;
        let tokens = match self
            .client
            .refresh(&endpoints, &saved.client_id, &saved.refresh_token)
            .await
        {
            Ok(tokens) => tokens,
            Err(failure) if !failure.may_be_consumed => {
                // The gateway did not consume the token (it never got there, or the rate limiter
                // turned it away), so it is still the grant's current one.
                tracing::warn!(code = %failure.error.code(), "NOEXP token renewal did not reach the token handler; the saved sign-in is kept");
                let restore = Arc::clone(&store);
                let kept = saved.clone();
                if let Err(error) = stored(move || restore.save_gateway_sign_in(&kept)).await {
                    self.release_grant(&endpoints, &saved).await;
                    return Err(error);
                }
                return Err(failure.error);
            }
            Err(failure) => {
                tracing::warn!(code = %failure.error.code(), "NOEXP token renewal failed; the consumed token will not be retried");
                self.release_grant(&endpoints, &saved).await;
                return Err(failure.error);
            }
        };
        let next = GatewaySignIn {
            client_id: saved.client_id.clone(),
            refresh_token: tokens.refresh_token.clone(),
        };
        if let Err(error) = stored(move || store.save_gateway_sign_in(&next)).await {
            if let Err(revoke_error) = self
                .client
                .revoke(&endpoints, &saved.client_id, &tokens.refresh_token)
                .await
            {
                tracing::warn!(code = %revoke_error.code(), "The unsaved renewed sign-in could not be revoked remotely");
            }
            return Err(error);
        }
        state.install(endpoints, &tokens);
        Ok(tokens.access_token)
    }

    /// Revokes a sign-in this client can no longer use, so it stops holding one of the user's
    /// App sign-in slots (contract §3.3, at most 10). The gateway ends the whole grant even for
    /// an already rotated refresh token.
    async fn release_grant(&self, endpoints: &OAuthEndpoints, saved: &GatewaySignIn) {
        match self
            .client
            .revoke(endpoints, &saved.client_id, &saved.refresh_token)
            .await
        {
            Ok(()) => tracing::warn!(
                "The unusable NOEXP sign-in was revoked; it no longer holds an App sign-in slot"
            ),
            Err(error) => {
                tracing::warn!(code = %error.code(), "The unusable NOEXP sign-in could not be revoked; it holds an App sign-in slot until revoked under MCP connections or expired")
            }
        }
    }

    /// Every account API operation uses this path. The lock covers token rotation and the one
    /// permitted 401 retry, as well as the operation's local writes (device setup).
    async fn authenticated<T, F, Fut>(&self, store: Arc<SqliteStore>, operation: F) -> AppResult<T>
    where
        F: Fn(Secret) -> Fut,
        Fut: Future<Output = AppResult<T>>,
    {
        let mut state = self.auth.lock().await;
        self.authenticated_locked(&mut state, store, operation)
            .await
    }

    pub(super) async fn authenticated_locked<T, F, Fut>(
        &self,
        state: &mut AuthState,
        store: Arc<SqliteStore>,
        operation: F,
    ) -> AppResult<T>
    where
        F: Fn(Secret) -> Fut,
        Fut: Future<Output = AppResult<T>>,
    {
        let token = self.access(state, Arc::clone(&store), false).await?;
        match operation(token).await {
            Err(error) if error.code() == ACCOUNT_SIGN_IN_REQUIRED => {
                let token = self.access(state, Arc::clone(&store), true).await?;
                let result = operation(token).await;
                if result
                    .as_ref()
                    .is_err_and(|e| e.code() == ACCOUNT_SIGN_IN_REQUIRED)
                {
                    // The renewal just rotated the grant; dropping it only locally would leave
                    // it holding an App sign-in slot, so release it like a failed renewal.
                    state.access = None;
                    let read = Arc::clone(&store);
                    let saved = read_stored(move || read.gateway_sign_in()).await?;
                    stored(move || store.clear_gateway_account(false)).await?;
                    if let (Some(saved), Some(endpoints)) = (saved, state.endpoints.take()) {
                        self.release_grant(&endpoints, &saved).await;
                    }
                }
                result
            }
            result => result,
        }
    }

    pub(crate) async fn status(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
    ) -> AppResult<super::AccountStatus> {
        let service = Arc::clone(self);
        keep_running(async move {
            let _auth = service.auth.lock().await;
            let reading = Arc::clone(&service);
            read_stored(move || super::AccountStatus::read(&store, &reading)).await
        })
        .await
    }

    pub(crate) async fn refresh_summary(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
    ) -> AppResult<AccountSummary> {
        let service = Arc::clone(self);
        keep_running(async move {
            service
                .authenticated(store, |token| {
                    let service = &service;
                    async move { service.client.account(&token).await }
                })
                .await
        })
        .await
    }

    pub(crate) async fn setup(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
        device_name: &str,
    ) -> AppResult<()> {
        let service = Arc::clone(self);
        let device_name = device_name.to_string();
        keep_running(async move {
            service
                .authenticated(Arc::clone(&store), |token| {
                    let store = Arc::clone(&store);
                    let service = &service;
                    let device_name = &device_name;
                    async move {
                        super::bootstrap::bootstrap_complete(
                            &service.client,
                            &token,
                            store,
                            device_name,
                        )
                        .await
                    }
                })
                .await
        })
        .await
    }

    pub(crate) async fn sign_out(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
        clear_app_key: bool,
    ) -> AppResult<SignOutResult> {
        let service = Arc::clone(self);
        keep_running(async move { service.sign_out_inner(store, clear_app_key).await }).await
    }

    /// Local credentials are removed even when remote revocation cannot be confirmed. The
    /// caller must display `remote_revoked=false` with the gateway's Connections link.
    async fn sign_out_inner(
        &self,
        store: Arc<SqliteStore>,
        clear_app_key: bool,
    ) -> AppResult<SignOutResult> {
        self.cancel_for_sign_out();
        let mut state = self.auth.lock().await;
        state.access = None;
        let read = Arc::clone(&store);
        let saved = read_stored(move || read.gateway_sign_in()).await?;
        stored(move || store.clear_gateway_account(clear_app_key)).await?;
        let Some(saved) = saved else {
            return Ok(SignOutResult {
                remote_revoked: true,
            });
        };
        let result = async {
            let endpoints = match &state.endpoints {
                Some(value) => value.clone(),
                None => self.client.discover().await?,
            };
            self.client
                .revoke(&endpoints, &saved.client_id, &saved.refresh_token)
                .await
        }
        .await;
        state.endpoints = None;
        if let Err(error) = &result {
            tracing::warn!(code = %error.code(), "Signed out locally; remote revocation could not be confirmed");
        }
        Ok(SignOutResult {
            remote_revoked: result.is_ok(),
        })
    }
}
