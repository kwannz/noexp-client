//! The NOEXP sign-in state machine both shells share (ACCT-SIGNIN-01). One sign-in is pending at
//! a time; it ends as `Done`, `Declined`, `Cancelled`, `TimedOut` or `Failed`, reported through
//! the `account:sign_in` event. The refresh token is saved to this build's slot of the secret
//! entry before the sign-in counts as done; the access token is never stored.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use kernel::{AccountSignInPayload, AppResult, EventSink, RunEvent, SignInPhase};
use net::account::{
    new_state, AccountClient, CallbackListener, CallbackOutcome, CallbackPage, OAuthEndpoints, Pkce,
};
use store::{GatewaySignIn, SqliteStore};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::dto::{PendingSignIn, SignInStarted};

struct Pending {
    login_id: String,
    expires_at: String,
    cancel: oneshot::Sender<()>,
}

pub(crate) struct AccountService {
    client: AccountClient,
    wait: Duration,
    pending: Mutex<Option<Pending>>,
}

/// Everything the waiting task needs once the browser is sent off.
struct Flow {
    login_id: String,
    endpoints: OAuthEndpoints,
    client_id: String,
    redirect_uri: String,
    pkce: Pkce,
    state: String,
}

fn emit(sink: &dyn EventSink, login_id: &str, phase: SignInPhase, error_code: Option<&str>) {
    sink.emit(RunEvent::AccountSignIn(AccountSignInPayload {
        login_id: login_id.to_string(),
        phase,
        error_code: error_code.map(str::to_string),
    }));
}

impl AccountService {
    pub(crate) fn new(client: AccountClient) -> AppResult<Self> {
        Ok(Self {
            client,
            wait: net::account::sign_in_wait()?,
            pending: Mutex::new(None),
        })
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn pending_sign_in(&self) -> Option<PendingSignIn> {
        self.pending().as_ref().map(|p| PendingSignIn {
            login_id: p.login_id.clone(),
            expires_at: p.expires_at.clone(),
        })
    }

    /// Stops the pending sign-in `login_id`; its task reports `Cancelled` and closes the port.
    /// A sign-in that already ended has nothing left to stop.
    pub(crate) fn cancel(&self, login_id: &str) {
        let mut pending = self.pending();
        if pending.as_ref().is_some_and(|p| p.login_id == login_id) {
            if let Some(p) = pending.take() {
                let _ended = p.cancel.send(());
            }
        }
    }

    /// Starts a sign-in: discovery, a loopback port, client registration, PKCE and the authorize
    /// URL, then (desktop) the system browser. Returns once the browser is sent off; a sign-in
    /// already pending is cancelled first.
    pub(crate) async fn start(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
        page: CallbackPage,
        open_browser: bool,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SignInStarted> {
        if let Some(previous) = self.pending().take() {
            let _ended = previous.cancel.send(());
        }
        let login_id = Uuid::new_v4().to_string();
        emit(sink.as_ref(), &login_id, SignInPhase::Opening, None);
        let prepared = self.prepare(&login_id).await;
        let (flow, listener, authorize_url) = match prepared {
            Ok(prepared) => prepared,
            Err(err) => {
                tracing::warn!(code = %err.code(), login_id = %login_id, "NOEXP sign-in could not start");
                emit(
                    sink.as_ref(),
                    &login_id,
                    SignInPhase::Failed,
                    Some(err.code()),
                );
                return Err(err);
            }
        };
        let opened = open_browser && self.open(&authorize_url, &login_id).await;
        let expires_at = (Utc::now()
            + chrono::Duration::from_std(self.wait).unwrap_or(chrono::Duration::zero()))
        .to_rfc3339();
        let (cancel, cancelled) = oneshot::channel();
        if let Some(previous) = self.pending().replace(Pending {
            login_id: login_id.clone(),
            expires_at: expires_at.clone(),
            cancel,
        }) {
            let _ended = previous.cancel.send(());
        }
        emit(sink.as_ref(), &login_id, SignInPhase::WaitingBrowser, None);
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let login_id = flow.login_id.clone();
            let (phase, code) = service
                .finish(flow, listener, page, store, cancelled, sink.as_ref())
                .await;
            let mut pending = service.pending();
            if pending.as_ref().is_some_and(|p| p.login_id == login_id) {
                *pending = None;
            }
            drop(pending);
            emit(sink.as_ref(), &login_id, phase, code.as_deref());
        });
        Ok(SignInStarted {
            login_id,
            authorize_url,
            opened,
            expires_at,
        })
    }

    async fn prepare(&self, login_id: &str) -> AppResult<(Flow, CallbackListener, String)> {
        let endpoints = self.client.discover().await?;
        let listener = CallbackListener::bind().await?;
        let redirect_uri = listener.redirect_uri();
        let client_id = self.client.register(&endpoints, &redirect_uri).await?;
        let pkce = Pkce::generate()?;
        let state = new_state()?;
        let authorize_url =
            self.client
                .authorize_url(&endpoints, &client_id, &redirect_uri, &pkce, &state);
        let flow = Flow {
            login_id: login_id.to_string(),
            endpoints,
            client_id,
            redirect_uri,
            pkce,
            state,
        };
        Ok((flow, listener, authorize_url))
    }

    /// Opens the authorize page in the system browser. A failure is logged and reported as
    /// `opened: false`, so the UI offers the link instead.
    async fn open(&self, authorize_url: &str, login_id: &str) -> bool {
        match drivers::open_https_url(authorize_url).await {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(code = %err.code(), login_id = %login_id, "The sign-in page was not opened; the link is offered instead");
                false
            }
        }
    }

    /// Waits for the browser, the deadline or a cancel, then exchanges the code and saves the
    /// sign-in. Returns the final phase and its error code.
    async fn finish(
        &self,
        flow: Flow,
        listener: CallbackListener,
        page: CallbackPage,
        store: Arc<SqliteStore>,
        mut cancelled: oneshot::Receiver<()>,
        sink: &dyn EventSink,
    ) -> (SignInPhase, Option<String>) {
        let outcome = tokio::select! {
            outcome = listener.wait(&flow.state, &page) => outcome,
            _ = &mut cancelled => return (SignInPhase::Cancelled, None),
            () = tokio::time::sleep(self.wait) => {
                tracing::warn!(code = "ACC-002", login_id = %flow.login_id, "The browser did not finish the sign-in in time");
                return (SignInPhase::TimedOut, Some("ACC-002".into()));
            }
        };
        let code = match outcome {
            CallbackOutcome::Code(code) => code,
            CallbackOutcome::Declined => return (SignInPhase::Declined, None),
            CallbackOutcome::Failed => {
                tracing::warn!(code = "ACC-004", login_id = %flow.login_id, "The authorize page returned an error");
                return (SignInPhase::Failed, Some("ACC-004".into()));
            }
            CallbackOutcome::Exhausted => {
                tracing::warn!(code = "ACC-001", login_id = %flow.login_id, "The callback port received no request with this sign-in's state");
                return (SignInPhase::Failed, Some("ACC-001".into()));
            }
        };
        emit(sink, &flow.login_id, SignInPhase::Exchanging, None);
        let exchanged = tokio::select! {
            exchanged = self.client.exchange_code(&flow.endpoints, &flow.client_id, &code, &flow.redirect_uri, &flow.pkce) => exchanged,
            _ = &mut cancelled => return (SignInPhase::Cancelled, None),
        };
        let tokens = match exchanged {
            Ok(tokens) => tokens,
            Err(err) => {
                tracing::warn!(code = %err.code(), login_id = %flow.login_id, "The sign-in code exchange failed");
                return (SignInPhase::Failed, Some(err.code().to_string()));
            }
        };
        let sign_in = GatewaySignIn {
            client_id: flow.client_id,
            refresh_token: tokens.refresh_token,
        };
        let saved = tokio::task::spawn_blocking(move || store.save_gateway_sign_in(&sign_in)).await;
        match saved {
            Ok(Ok(())) => (SignInPhase::Done, None),
            Ok(Err(err)) => {
                tracing::error!(code = "ACC-037", cause = %err.code(), login_id = %flow.login_id, "The sign-in could not be saved; its tokens were discarded");
                (SignInPhase::Failed, Some(SAVE_FAILED.into()))
            }
            Err(join) => {
                tracing::error!(code = "ACC-037", error = %join, login_id = %flow.login_id, "Saving the sign-in stopped; its tokens were discarded");
                (SignInPhase::Failed, Some(SAVE_FAILED.into()))
            }
        }
    }
}

/// The sign-in reached neither the keychain nor the `0600` fallback file.
const SAVE_FAILED: &str = "ACC-037";
