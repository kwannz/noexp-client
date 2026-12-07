//! Account API envelope and reason codes. Gateway messages are untrusted and never exposed.
use kernel::{AccountSummary, AppError, AppResult, ErrorClass, Secret, ACCOUNT_SIGN_IN_REQUIRED};
use reqwest::{Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::{Duration, Instant};

use super::oauth::{unreachable_gateway, REQUEST_TIMEOUT};
use super::AccountClient;

#[derive(Deserialize)]
struct Envelope<T> {
    code: u16,
    data: T,
}

pub(super) fn invalid_response() -> AppError {
    AppError::coded(
        "ACC-035",
        ErrorClass::Bug,
        "The NOEXP account response is incomplete or invalid",
    )
}

/// The only mapping from gateway client-API reasons to client errors. Refresh is allowed only
/// for HTTP 401, never for availability, access-policy or quota failures.
pub(super) async fn client_response<T: DeserializeOwned>(
    client: &AccountClient,
    response: Response,
) -> AppResult<T> {
    let status = response.status();
    if status == StatusCode::TOO_MANY_REQUESTS {
        let deadline = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
        match deadline {
            Some(deadline) => {
                let mut current = client
                    .retry_after
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *current = Some(current.map_or(deadline, |current| current.max(deadline)));
            }
            None => {
                tracing::warn!("The NOEXP rate-limit response had no usable Retry-After seconds")
            }
        }
    }
    let text = Secret::new(response.text().await.map_err(|e| unreachable_gateway(&e))?);
    if status == StatusCode::OK {
        let envelope: Envelope<T> =
            serde_json::from_str(text.expose()).map_err(|_| invalid_response())?;
        return if envelope.code == 0 {
            Ok(envelope.data)
        } else {
            Err(invalid_response())
        };
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err(sign_in_required());
    }
    let body: serde_json::Value = match serde_json::from_str(text.expose()) {
        Ok(body) => body,
        Err(_) => {
            tracing::warn!(
                status = status.as_u16(),
                "NOEXP account error response was not JSON"
            );
            serde_json::Value::Null
        }
    };
    let reason = body
        .get("reason")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("unknown");
    let (code, class, message) = match reason {
        "APP_GROUP_NOT_CONFIGURED" | "APP_GROUP_UNAVAILABLE" | "CLIENT_API_NOT_CONFIGURED" => (
            "ACC-020",
            ErrorClass::UserFixable,
            "The gateway has not enabled this app; contact its administrator",
        ),
        "APP_GROUP_NOT_ALLOWED" | "ADMIN_PUBLIC_LOGIN_DISABLED" | "CLIENT_ORIGIN_DENIED" => (
            "ACC-021",
            ErrorClass::UserFixable,
            "This account cannot use the app from this connection; contact the administrator",
        ),
        "ACCOUNT_UNAVAILABLE"
        | "USAGE_UNAVAILABLE"
        | "BETA_CREDIT_UNAVAILABLE"
        | "CLIENT_AUTH_UNAVAILABLE"
        | "CLIENT_RATE_LIMIT_UNAVAILABLE" => (
            "ACC-022",
            ErrorClass::Transient,
            "Account information is temporarily unavailable",
        ),
        "BACKEND_MODE_ACTIVE" => (
            "ACC-023",
            ErrorClass::UserFixable,
            "The gateway has disabled self-service; contact its administrator",
        ),
        "APP_KEY_LIMIT" | "API_KEY_COUNT_EXCEEDED" => (
            "ACC-024",
            ErrorClass::UserFixable,
            "The account has too many keys; remove an unused key in the console",
        ),
        "APP_DEVICE_INVALID" => (
            "ACC-025",
            ErrorClass::Bug,
            "The gateway rejected the device information",
        ),
        "APP_BOOTSTRAP_BUSY" | "APP_BOOTSTRAP_CONFLICT" => (
            "ACC-026",
            ErrorClass::Transient,
            "Device setup is busy; try again later",
        ),
        "API_KEY_CREATE_RATE_LIMITED" | "CLIENT_RATE_LIMITED" => return Err(rate_limited()),
        _ => (
            "ACC-028",
            ErrorClass::Transient,
            "The gateway could not complete the account request",
        ),
    };
    tracing::warn!(
        code,
        status = status.as_u16(),
        "NOEXP account request was refused"
    );
    Err(AppError::coded(code, class, message))
}

pub(super) fn sign_in_required() -> AppError {
    AppError::coded(
        ACCOUNT_SIGN_IN_REQUIRED,
        ErrorClass::UserFixable,
        "The NOEXP sign-in has expired; sign in again",
    )
}

fn rate_limited() -> AppError {
    AppError::coded(
        "ACC-027",
        ErrorClass::Transient,
        "The gateway is rate limiting requests; wait before trying again",
    )
}

impl AccountClient {
    pub(super) fn check_account_rate_limit(&self) -> AppResult<()> {
        let mut deadline = self
            .retry_after
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if deadline.is_some_and(|deadline| deadline > Instant::now()) {
            return Err(rate_limited());
        }
        *deadline = None;
        Ok(())
    }

    pub async fn account(&self, access_token: &Secret) -> AppResult<AccountSummary> {
        self.check_account_rate_limit()?;
        let response = self
            .client
            .get(self.origin.url("/api/v1/client/account"))
            .timeout(REQUEST_TIMEOUT)
            .bearer_auth(access_token.expose())
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        let mut account: AccountSummary = client_response(self, response).await?;
        // Never invent an email: trim the gateway value and store an absent/empty field as None.
        account.email = account.email.and_then(|email| {
            let email = email.trim();
            if email.is_empty() {
                None
            } else {
                Some(email.to_string())
            }
        });
        // The public numbers must survive JSON/JavaScript without becoming fabricated values.
        let valid_amount = |amount: f64| amount.is_finite() && amount >= 0.0;
        if !account.balance.is_finite()
            || account.currency != "USD"
            || !valid_amount(account.month.cost)
            || !valid_amount(account.month.actual_cost)
            || account.month.requests > 9_007_199_254_740_991
            || account.month.total_tokens > 9_007_199_254_740_991
            || account
                .low_balance_threshold
                .is_some_and(|v| !valid_amount(v) || v == 0.0)
            || account.beta_credit.amount.is_some_and(|v| !valid_amount(v))
            || !matches!(
                account.beta_credit.status.as_str(),
                "granted" | "not_granted" | "disabled" | "budget_exhausted"
            )
        {
            return Err(invalid_response());
        }
        Ok(account)
    }
}
