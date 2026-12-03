//! Account commands: the account status read, NOEXP sign-in (ACCT-SIGNIN-01) and the desktop's
//! gateway page launcher (EXT-OPEN-01).

use std::sync::Arc;

use kernel::{AppResult, EventSink};

use crate::account::{
    validate_device_name, AccountStatus, CallbackCopy, GatewayPage, SignInStarted,
};
use crate::command_registry::CommandSource;
use crate::AppContext;

impl AppContext {
    pub(crate) async fn noexp_account_status(&self) -> AppResult<AccountStatus> {
        self.account.status(Arc::clone(&self.store)).await
    }

    /// The desktop window opens the authorize page in the system browser; the Web shell's page
    /// opens it itself, so the server never opens a browser on its own machine.
    pub(crate) async fn noexp_sign_in_start(
        &self,
        device_name: &str,
        callback_copy: CallbackCopy,
        source: CommandSource,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SignInStarted> {
        let device_name = validate_device_name(device_name)?;
        let page = callback_copy.into_page()?;
        let open_browser = matches!(source, CommandSource::Native);
        self.account
            .start(
                Arc::clone(&self.store),
                page,
                device_name,
                open_browser,
                sink,
            )
            .await
    }

    pub(crate) fn noexp_sign_in_cancel(&self, login_id: &str) -> AppResult<()> {
        self.account.cancel(login_id)
    }

    pub(crate) async fn noexp_sign_in_open(&self, login_id: &str) -> AppResult<()> {
        self.account.reopen(login_id).await
    }

    pub(crate) async fn noexp_account_refresh(&self) -> AppResult<kernel::AccountSummary> {
        self.account.refresh_summary(Arc::clone(&self.store)).await
    }

    pub(crate) async fn noexp_account_setup(&self, device_name: &str) -> AppResult<()> {
        let name = validate_device_name(device_name)?;
        self.account.setup(Arc::clone(&self.store), &name).await
    }

    pub(crate) async fn noexp_sign_out(
        &self,
        clear_app_key: bool,
    ) -> AppResult<crate::account::SignOutResult> {
        self.account
            .sign_out(Arc::clone(&self.store), clear_app_key)
            .await
    }

    pub(crate) async fn open_noexp_page(&self, page: GatewayPage) -> AppResult<()> {
        drivers::open_https_url(&page.url()).await
    }
}
