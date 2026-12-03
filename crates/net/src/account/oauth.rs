//! NOEXP account sign-in over OAuth 2.1 as a public client with PKCE (S256), exactly as the
//! gateway contract defines it (sub2api `docs/noexp-client/contract.md` §3): discovery and its
//! validation, dynamic registration, the authorize URL and the code exchange. Requests carry no
//! `Authorization` header, no `Origin`, no cookies, and never follow a redirect.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kernel::{AppError, AppResult, ErrorClass, Secret};
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::GatewayOrigin;

const RESOURCE_PATH: &str = "/api/v1/client";
const PROTECTED_RESOURCE_PATH: &str = "/.well-known/oauth-protected-resource/api/v1/client";
const AUTHORIZATION_SERVER_PATH: &str = "/.well-known/oauth-authorization-server";
const SCOPE: &str = "app";
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The NOEXP account API of this build's gateway origin.
#[derive(Clone)]
pub struct AccountClient {
    pub(super) client: reqwest::Client,
    pub(super) origin: GatewayOrigin,
    pub(super) retry_after: Arc<Mutex<Option<Instant>>>,
}

/// The authorization server's endpoints, after validation against this build's origin.
#[derive(Debug, Clone)]
pub struct OAuthEndpoints {
    authorization: Url,
    token: Url,
    registration: Url,
    revocation: Url,
}

/// A PKCE pair. The verifier never leaves Rust; only the challenge goes into the authorize URL.
pub struct Pkce {
    verifier: Secret,
    challenge: String,
}

/// A failed token renewal. `may_be_consumed` is false only when the gateway certainly did not
/// consume the refresh token: the request never left this machine (no connection, DNS or TLS
/// failure, a request that could not be built, or a Retry-After cooldown still running), or
/// the gateway's rate limiter answered 429 before any token handling.
#[derive(Debug)]
pub struct RefreshFailure {
    pub error: AppError,
    pub may_be_consumed: bool,
}

/// What the code exchange returns, already checked to be an App sign-in.
pub struct TokenSet {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub expires_in: u64,
}

#[derive(Deserialize)]
struct ProtectedResource {
    resource: String,
    authorization_servers: Vec<String>,
}

#[derive(Deserialize)]
struct AuthorizationServer {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: String,
    revocation_endpoint: String,
    code_challenge_methods_supported: Vec<String>,
}

#[derive(Deserialize)]
struct Registered {
    client_id: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    token_type: String,
    scope: String,
    expires_in: u64,
}

/// Which request an OAuth error answered; an expired code is the user's to redo, a malformed
/// request is ours to fix.
#[derive(Clone, Copy)]
enum Step {
    Register,
    Exchange,
    Refresh,
}

fn discovery_invalid(detail: impl Into<String>) -> AppError {
    AppError::coded(
        "ACC-030",
        ErrorClass::Bug,
        format!(
            "The NOEXP gateway's sign-in discovery did not match this build: {}",
            detail.into()
        ),
    )
}

pub(super) fn unreachable_gateway(error: &reqwest::Error) -> AppError {
    tracing::warn!(
        code = "ACC-034",
        timeout = error.is_timeout(),
        "NOEXP sign-in request failed"
    );
    AppError::coded(
        "ACC-034",
        ErrorClass::Transient,
        "The NOEXP gateway could not be reached",
    )
}

fn gateway_busy() -> AppError {
    AppError::coded(
        "ACC-005",
        ErrorClass::Transient,
        "The NOEXP gateway could not complete the sign-in request right now",
    )
}

/// Maps an OAuth error response by its `error` code only; the description is never shown.
/// A 429 comes from the gateway's limiter in front of the OAuth endpoints, before any OAuth
/// handling, so it is a rate limit whatever its body says.
fn oauth_failure(status: StatusCode, body: &str, step: Step) -> AppError {
    if status == StatusCode::TOO_MANY_REQUESTS {
        let error = super::client_api::rate_limited();
        tracing::warn!(code = %error.code(), "NOEXP sign-in request was rate limited");
        return error;
    }
    let raw_code = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string));
    let code = raw_code.as_deref().filter(|value| {
        matches!(
            *value,
            "server_error"
                | "temporarily_unavailable"
                | "invalid_grant"
                | "invalid_client"
                | "invalid_request"
                | "invalid_target"
                | "unsupported_grant_type"
                | "invalid_scope"
        )
    });
    tracing::warn!(
        code = "ACC-004",
        status = status.as_u16(),
        oauth_error = code.as_deref().unwrap_or("none"),
        "NOEXP sign-in request was refused"
    );
    match code.as_deref() {
        _ if status.is_server_error() => gateway_busy(),
        Some("server_error") | Some("temporarily_unavailable") => gateway_busy(),
        Some("invalid_grant") | Some("invalid_client") if matches!(step, Step::Refresh) => {
            super::client_api::sign_in_required()
        }
        Some("invalid_grant") if matches!(step, Step::Exchange) => AppError::coded(
            "ACC-007",
            ErrorClass::UserFixable,
            "The sign-in took too long or was already used; sign in again",
        ),
        _ => AppError::coded(
            "ACC-004",
            ErrorClass::Bug,
            format!(
                "The NOEXP gateway refused the sign-in request ({}, {})",
                status.as_u16(),
                code.as_deref().unwrap_or("no OAuth error code")
            ),
        ),
    }
}

/// Random bytes as unpadded base64url.
fn random_urlsafe(bytes: usize) -> AppResult<String> {
    let mut buf = vec![0_u8; bytes];
    getrandom::fill(&mut buf).map_err(|err| {
        AppError::Internal(format!("The system random source is unavailable: {err}"))
    })?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// A fresh OAuth `state`: 32 random bytes.
pub fn new_state() -> AppResult<String> {
    random_urlsafe(32)
}

impl Pkce {
    /// A new pair: a 43-character verifier from 32 random bytes.
    pub fn generate() -> AppResult<Self> {
        Ok(Self::from_verifier(Secret::new(random_urlsafe(32)?)))
    }

    /// The S256 pair for `verifier`: challenge = base64url(SHA-256(verifier)).
    pub fn from_verifier(verifier: Secret) -> Self {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose().as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

impl AccountClient {
    pub(crate) fn new(client: reqwest::Client, origin: GatewayOrigin) -> Self {
        Self {
            client,
            origin,
            retry_after: Arc::new(Mutex::new(None)),
        }
    }

    fn resource(&self) -> String {
        self.origin.url(RESOURCE_PATH)
    }

    /// An endpoint from the metadata, accepted only on exactly this build's origin.
    fn own_endpoint(&self, name: &str, raw: &str) -> AppResult<Url> {
        let url = Url::parse(raw).map_err(|_| discovery_invalid(format!("{name} is not a URL")))?;
        if !self.origin.owns(&url) || url.fragment().is_some() || url.query().is_some() {
            return Err(discovery_invalid(format!(
                "{name} is not on {}",
                self.origin.as_str()
            )));
        }
        Ok(url)
    }

    async fn metadata<T: serde::de::DeserializeOwned>(&self, path: &str) -> AppResult<T> {
        let response = self
            .client
            .get(self.origin.url(path))
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        let status = response.status();
        if status == StatusCode::SERVICE_UNAVAILABLE {
            return Err(gateway_busy());
        }
        if status != StatusCode::OK {
            return Err(discovery_invalid(format!(
                "{path} answered {}",
                status.as_u16()
            )));
        }
        let body = response.text().await.map_err(|e| unreachable_gateway(&e))?;
        serde_json::from_str(&body)
            .map_err(|_| discovery_invalid(format!("{path} is not valid metadata")))
    }

    /// Reads and validates both metadata documents (contract §3.1): the resource and issuer are
    /// this build's origin, and every endpoint is on that same origin.
    pub async fn discover(&self) -> AppResult<OAuthEndpoints> {
        let origin = self.origin.as_str();
        let resource: ProtectedResource = self.metadata(PROTECTED_RESOURCE_PATH).await?;
        if resource.resource != self.resource()
            || !resource.authorization_servers.iter().any(|s| s == origin)
        {
            return Err(discovery_invalid(
                "the protected resource is not this gateway's",
            ));
        }
        let server: AuthorizationServer = self.metadata(AUTHORIZATION_SERVER_PATH).await?;
        if server.issuer != origin {
            return Err(discovery_invalid("the issuer is not this gateway"));
        }
        if !server
            .code_challenge_methods_supported
            .iter()
            .any(|m| m == "S256")
        {
            return Err(discovery_invalid("S256 PKCE is not offered"));
        }
        Ok(OAuthEndpoints {
            revocation: self.own_endpoint("revocation_endpoint", &server.revocation_endpoint)?,
            authorization: self
                .own_endpoint("authorization_endpoint", &server.authorization_endpoint)?,
            token: self.own_endpoint("token_endpoint", &server.token_endpoint)?,
            registration: self
                .own_endpoint("registration_endpoint", &server.registration_endpoint)?,
        })
    }

    /// Registers a public client for this sign-in's loopback `redirect_uri` (contract §3.2).
    pub async fn register(
        &self,
        endpoints: &OAuthEndpoints,
        redirect_uri: &str,
    ) -> AppResult<String> {
        self.check_account_rate_limit()?;
        let response = self
            .client
            .post(endpoints.registration.clone())
            .timeout(REQUEST_TIMEOUT)
            .json(&json!({
                "client_name": "NOEXP",
                "token_endpoint_auth_method": "none",
                "redirect_uris": [redirect_uri],
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
            }))
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        let status = response.status();
        self.note_retry_after(&response);
        let body = response.text().await.map_err(|e| unreachable_gateway(&e))?;
        if status != StatusCode::CREATED {
            return Err(oauth_failure(status, &body, Step::Register));
        }
        match serde_json::from_str::<Registered>(&body) {
            Ok(registered) if !registered.client_id.trim().is_empty() => Ok(registered.client_id),
            _ => Err(oauth_failure(status, "", Step::Register)),
        }
    }

    /// The page the browser opens (contract §3.3). None of its parameters is a credential.
    pub fn authorize_url(
        &self,
        endpoints: &OAuthEndpoints,
        client_id: &str,
        redirect_uri: &str,
        pkce: &Pkce,
        state: &str,
    ) -> String {
        let mut url = endpoints.authorization.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", SCOPE)
            .append_pair("resource", &self.resource())
            .append_pair("code_challenge", pkce.challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state);
        url.into()
    }

    /// Trades the authorization code for App tokens (contract §3.4) and checks that they are.
    pub async fn exchange_code(
        &self,
        endpoints: &OAuthEndpoints,
        client_id: &str,
        code: &Secret,
        redirect_uri: &str,
        pkce: &Pkce,
    ) -> AppResult<TokenSet> {
        let resource = self.resource();
        let response = self
            .client
            .post(endpoints.token.clone())
            .timeout(REQUEST_TIMEOUT)
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("code", code.expose()),
                ("redirect_uri", redirect_uri),
                ("code_verifier", pkce.verifier.expose()),
                ("resource", resource.as_str()),
            ])
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        let status = response.status();
        self.note_retry_after(&response);
        let body = Secret::new(response.text().await.map_err(|e| unreachable_gateway(&e))?);
        if status != StatusCode::OK {
            return Err(oauth_failure(status, body.expose(), Step::Exchange));
        }
        decode_tokens(body.expose())
    }

    pub async fn refresh(
        &self,
        endpoints: &OAuthEndpoints,
        client_id: &str,
        refresh_token: &Secret,
    ) -> Result<TokenSet, RefreshFailure> {
        let sent = |error| RefreshFailure {
            error,
            may_be_consumed: true,
        };
        self.check_account_rate_limit()
            .map_err(|error| RefreshFailure {
                error,
                may_be_consumed: false,
            })?;
        let resource = self.resource();
        let response = self
            .client
            .post(endpoints.token.clone())
            .timeout(REQUEST_TIMEOUT)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", client_id),
                ("refresh_token", refresh_token.expose()),
                ("resource", resource.as_str()),
                ("scope", SCOPE),
            ])
            .send()
            .await
            .map_err(|e| RefreshFailure {
                error: unreachable_gateway(&e),
                may_be_consumed: !(e.is_connect() || e.is_builder()),
            })?;
        let status = response.status();
        self.note_retry_after(&response);
        let body = Secret::new(
            response
                .text()
                .await
                .map_err(|e| sent(unreachable_gateway(&e)))?,
        );
        if status != StatusCode::OK {
            return Err(RefreshFailure {
                error: oauth_failure(status, body.expose(), Step::Refresh),
                may_be_consumed: status != StatusCode::TOO_MANY_REQUESTS,
            });
        }
        decode_tokens(body.expose()).map_err(sent)
    }

    pub async fn revoke(
        &self,
        endpoints: &OAuthEndpoints,
        client_id: &str,
        token: &Secret,
    ) -> AppResult<()> {
        let response = self
            .client
            .post(endpoints.revocation.clone())
            .timeout(REQUEST_TIMEOUT)
            .form(&[("client_id", client_id), ("token", token.expose())])
            .send()
            .await
            .map_err(|e| unreachable_gateway(&e))?;
        if response.status() != StatusCode::OK {
            return Err(gateway_busy());
        }
        Ok(())
    }
}

fn decode_tokens(body: &str) -> AppResult<TokenSet> {
    match serde_json::from_str::<TokenResponse>(body) {
        Ok(tokens)
            if tokens.token_type == "Bearer"
                && tokens.scope == SCOPE
                && tokens.access_token.starts_with("app_at_")
                && tokens.refresh_token.starts_with("app_rt_")
                && (1..=86_400).contains(&tokens.expires_in) =>
        {
            Ok(TokenSet {
                access_token: Secret::new(tokens.access_token),
                refresh_token: Secret::new(tokens.refresh_token),
                expires_in: tokens.expires_in,
            })
        }
        _ => Err(AppError::coded(
            "ACC-004",
            ErrorClass::Bug,
            "The NOEXP gateway answered with tokens that are not a valid App sign-in",
        )),
    }
}
