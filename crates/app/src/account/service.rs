//! The NOEXP sign-in state machine both shells share (ACCT-SIGNIN-01). One sign-in is pending at
//! a time; it ends as `Done`, `Declined`, `Cancelled`, `TimedOut` or `Failed`, reported through
//! the `account:sign_in` event. The refresh token is saved to this build's slot of the secret
//! entry before the sign-in counts as done; the access token is never stored.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::session::{read_stored, stored, AuthState};
use chrono::Utc;
use kernel::{AccountSignInPayload, AppResult, EventSink, RunEvent, SignInPhase};
use net::account::{
    new_state, AccountClient, CallbackListener, CallbackOutcome, CallbackPage, OAuthEndpoints, Pkce,
};
use store::{GatewaySignIn, SqliteStore};
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use uuid::Uuid;

use super::dto::{PendingSignIn, SignInStarted};

struct Pending {
    login_id: String,
    expires_at: String,
    /// Available only until a valid callback arrives; never persisted.
    authorize_url: Option<String>,
    cancel: oneshot::Sender<()>,
    cancellable: bool,
}

pub(crate) struct AccountService {
    pub(super) client: AccountClient,
    pub(super) auth: AsyncMutex<AuthState>,
    starts: AsyncMutex<()>,
    generation: AtomicU64,
    wait: Duration,
    pending: Mutex<Option<Pending>>,
}

/// Everything the waiting task needs once the browser is sent off.
struct Flow {
    login_id: String,
    generation: u64,
    device_name: String,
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

fn setup_in_progress() -> kernel::AppError {
    kernel::AppError::coded(
        "ACC-009",
        kernel::ErrorClass::Transient,
        "Device setup is being saved; wait for it to finish before cancelling or signing in again",
    )
}

impl AccountService {
    pub(crate) fn new(client: AccountClient) -> AppResult<Self> {
        Ok(Self {
            client,
            auth: AsyncMutex::new(AuthState::default()),
            starts: AsyncMutex::new(()),
            generation: AtomicU64::new(0),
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
            can_open_authorization_page: p.authorize_url.is_some(),
        })
    }

    /// NC-CL-09-NATIVE-OPEN: only the service's current waiting login may open a page.
    /// Reading under the pending lock orders this with cancel/callback; release it before the
    /// launcher awaits. A cancellation after this point may still let the OS open the old page,
    /// but the cancelled flow can never commit credentials.
    pub(crate) async fn reopen(&self, login_id: &str) -> AppResult<()> {
        let authorize_url = {
            let pending = self.pending();
            let active = pending.as_ref().filter(|value| value.login_id == login_id);
            if active.is_some_and(|value| !value.cancellable) {
                return Err(setup_in_progress());
            }
            active
                .and_then(|value| value.authorize_url.clone())
                .ok_or_else(|| {
                    kernel::AppError::coded(
                        "ACC-011",
                        kernel::ErrorClass::UserFixable,
                        "This sign-in authorization page is no longer available",
                    )
                })?
        };
        drivers::open_https_url(&authorize_url).await.map_err(|error| {
            tracing::warn!(code = %error.code(), login_id, "The sign-in page could not be reopened");
            // OS launcher diagnostics may echo the URL; never return authorization parameters.
            kernel::AppError::coded(error.code(), error.class(), "Could not open the sign-in page in the default browser")
        })
    }

    /// Stops the pending sign-in `login_id`; its task reports `Cancelled` and closes the port.
    /// A sign-in that already ended has nothing left to stop.
    pub(crate) fn cancel(&self, login_id: &str) -> AppResult<()> {
        let mut pending = self.pending();
        if let Some(active) = pending.as_ref().filter(|value| value.login_id == login_id) {
            if !active.cancellable {
                return Err(setup_in_progress());
            }
            self.generation.fetch_add(1, Ordering::SeqCst);
            if let Some(pending) = pending.take() {
                let _ended = pending.cancel.send(());
            }
        }
        Ok(())
    }

    fn begin_sign_in(&self) -> AppResult<u64> {
        let mut pending = self.pending();
        if pending.as_ref().is_some_and(|value| !value.cancellable) {
            return Err(setup_in_progress());
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(previous) = pending.take() {
            let _ended = previous.cancel.send(());
        }
        Ok(generation)
    }

    pub(super) fn cancel_for_sign_out(&self) {
        let mut pending = self.pending();
        // Once setup commits, sign-out waits for the auth lock and then removes/revokes the
        // result according to the user's clear-App-Key choice. It cannot claim a rollback.
        if pending.as_ref().is_some_and(|value| !value.cancellable) {
            return;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(previous) = pending.take() {
            let _ended = previous.cancel.send(());
        }
    }

    fn begin_commit(&self, flow: &Flow) -> bool {
        let mut pending = self.pending();
        let Some(pending) = pending
            .as_mut()
            .filter(|pending| pending.login_id == flow.login_id)
        else {
            return false;
        };
        if !self.current(flow.generation) {
            return false;
        }
        // After the exchange, setup commits credentials and a device Key. Cancellation no
        // longer promises to undo that commit; the UI removes Cancel in SettingUp.
        pending.cancellable = false;
        true
    }

    fn current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    /// Starts a sign-in: discovery, a loopback port, client registration, PKCE and the authorize
    /// URL, then (desktop) the system browser. Returns once the browser is sent off; a sign-in
    /// already pending is cancelled first.
    pub(crate) async fn start(
        self: &Arc<Self>,
        store: Arc<SqliteStore>,
        page: CallbackPage,
        device_name: String,
        open_browser: bool,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SignInStarted> {
        // A second Web page may still show Sign in while another page already completed it.
        // Check under the same lock as begin_commit; replacing a login would abandon its grant.
        if self
            .pending()
            .as_ref()
            .is_some_and(|pending| !pending.cancellable)
        {
            return Err(setup_in_progress());
        }
        let generation = {
            let _auth = self.auth.lock().await;
            let reading = Arc::clone(&store);
            if read_stored(move || reading.gateway_sign_in())
                .await?
                .is_some()
            {
                return Err(kernel::AppError::coded(
                    "ACC-010",
                    kernel::ErrorClass::UserFixable,
                    "A NOEXP account is already signed in; sign out before signing in again",
                ));
            }
            self.begin_sign_in()?
        };
        let _starting = self.starts.lock().await;
        if !self.current(generation) {
            return Err(kernel::AppError::Cancelled("Sign-in was superseded".into()));
        }
        let login_id = Uuid::new_v4().to_string();
        emit(sink.as_ref(), &login_id, SignInPhase::Opening, None);
        drivers::refresh_system_proxy();
        let prepared = self.prepare(&login_id, generation, device_name).await;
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
        if !self.current(generation) {
            emit(sink.as_ref(), &login_id, SignInPhase::Cancelled, None);
            return Err(kernel::AppError::Cancelled("Sign-in was cancelled".into()));
        }
        let opened = open_browser && self.open(&authorize_url, &login_id).await;
        let expires_at = (Utc::now()
            + chrono::Duration::from_std(self.wait).unwrap_or(chrono::Duration::zero()))
        .to_rfc3339();
        let (cancel, cancelled) = oneshot::channel();
        if let Some(previous) = self.pending().replace(Pending {
            login_id: login_id.clone(),
            expires_at: expires_at.clone(),
            authorize_url: Some(authorize_url.clone()),
            cancel,
            cancellable: true,
        }) {
            let _ended = previous.cancel.send(());
        }
        if !self.current(generation) {
            self.cancel(&login_id)?;
            emit(sink.as_ref(), &login_id, SignInPhase::Cancelled, None);
            return Err(kernel::AppError::Cancelled("Sign-in was cancelled".into()));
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

    async fn prepare(
        &self,
        login_id: &str,
        generation: u64,
        device_name: String,
    ) -> AppResult<(Flow, CallbackListener, String)> {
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
            generation,
            device_name,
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
                tracing::warn!(code = "ACC-003", login_id = %flow.login_id, "The authorize page returned an error");
                return (SignInPhase::Failed, Some("ACC-003".into()));
            }
            CallbackOutcome::Exhausted => {
                tracing::warn!(code = "ACC-001", login_id = %flow.login_id, "The callback port received no request with this sign-in's state");
                return (SignInPhase::Failed, Some("ACC-001".into()));
            }
        };
        {
            let mut pending = self.pending();
            let Some(active) = pending
                .as_mut()
                .filter(|value| value.login_id == flow.login_id)
            else {
                return (SignInPhase::Cancelled, None);
            };
            if !self.current(flow.generation) {
                return (SignInPhase::Cancelled, None);
            }
            active.authorize_url.take();
        }
        emit(sink, &flow.login_id, SignInPhase::Exchanging, None);
        drivers::refresh_system_proxy();
        // Finish an exchange already sent to the gateway. If cancelled, revoke the returned
        // grant rather than abandoning a token response and leaving an invisible live login.
        let exchanged = self
            .client
            .exchange_code(
                &flow.endpoints,
                &flow.client_id,
                &code,
                &flow.redirect_uri,
                &flow.pkce,
            )
            .await;
        let tokens = match exchanged {
            Ok(tokens) => tokens,
            Err(err) => {
                tracing::warn!(code = %err.code(), login_id = %flow.login_id, "The sign-in code exchange failed");
                return (SignInPhase::Failed, Some(err.code().to_string()));
            }
        };
        let mut auth = self.auth.lock().await;
        if !self.begin_commit(&flow) {
            if let Err(error) = self
                .client
                .revoke(&flow.endpoints, &flow.client_id, &tokens.refresh_token)
                .await
            {
                tracing::warn!(code = %error.code(), "A cancelled sign-in could not be revoked remotely");
                return (SignInPhase::Failed, Some("ACC-039".into()));
            }
            return (SignInPhase::Cancelled, None);
        }
        emit(sink, &flow.login_id, SignInPhase::SettingUp, None);
        auth.clear();
        let sign_in = GatewaySignIn {
            client_id: flow.client_id.clone(),
            refresh_token: tokens.refresh_token.clone(),
        };
        // A new account must never continue spending a previous account's App Key. Hand-entered
        // keys remain available until setup explicitly installs this account's new App Key.
        let save_store = Arc::clone(&store);
        if let Err(error) = stored(move || {
            save_store.clear_gateway_account(true)?;
            save_store.save_gateway_sign_in(&sign_in)
        })
        .await
        {
            if let Err(revoke_error) = self
                .client
                .revoke(&flow.endpoints, &flow.client_id, &tokens.refresh_token)
                .await
            {
                tracing::warn!(code = %revoke_error.code(), "An unsaved sign-in could not be revoked remotely");
            }
            return (SignInPhase::Failed, Some(error.code().to_string()));
        }
        auth.install(flow.endpoints.clone(), &tokens);
        let result = self
            .authenticated_locked(&mut auth, Arc::clone(&store), |token| {
                let store = Arc::clone(&store);
                let device_name = &flow.device_name;
                async move {
                    super::bootstrap::bootstrap_complete(&self.client, &token, store, device_name)
                        .await
                }
            })
            .await;
        match result {
            Ok(()) => (SignInPhase::Done, None),
            Err(error) => {
                tracing::warn!(code = %error.code(), "Signed in, but device setup failed");
                (SignInPhase::Failed, Some(error.code().to_string()))
            }
        }
    }
}
