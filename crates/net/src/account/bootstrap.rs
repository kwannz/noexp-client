//! Device App Key creation uses the same account client, origin and envelope as account reads.
//! The bootstrap balance is deliberately not exposed: `/client/account` owns displayed balances.
use kernel::{AppError, AppResult, ErrorClass, Secret};
use serde::Deserialize;
use serde_json::json;

use super::client_api::client_response;
use super::oauth::{unreachable_gateway, REQUEST_TIMEOUT};
use super::AccountClient;

#[derive(Deserialize)]
struct BootstrapResponse {
    api_key: AppKey,
}

#[derive(Deserialize)]
struct AppKey {
    key: String,
    status: String,
    source: String,
}

impl AccountClient {
    /// Requests this installation's key. No secret or balance is returned to the frontend.
    pub async fn bootstrap(
        &self,
        access_token: &Secret,
        device_id: &str,
        device_name: &str,
    ) -> AppResult<Secret> {
        self.check_account_rate_limit()?;
        let response = self
            .client
            .post(self.origin.url("/api/v1/client/bootstrap"))
            .timeout(REQUEST_TIMEOUT)
            .bearer_auth(access_token.expose())
            .json(&json!({"device_id":device_id,"device_name":device_name}))
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        let bootstrap: BootstrapResponse = client_response(self, response).await?;
        let key = bootstrap.api_key;
        if key.source != "app"
            || !key.key.starts_with("sk-")
            || key.key.trim() != key.key
            || key.key.len() <= 3
        {
            return Err(AppError::coded(
                "ACC-032",
                ErrorClass::Bug,
                "The NOEXP gateway did not return a valid App Key",
            ));
        }
        if key.status != "active" {
            return Err(AppError::coded("ACC-033", ErrorClass::UserFixable,
                "This device's App Key is disabled; enable it in the console or delete it before signing in again"));
        }
        Ok(Secret::new(key.key))
    }
}
