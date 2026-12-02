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
    pub(crate) fn noexp_account_status(&self) -> AppResult<AccountStatus> {
        AccountStatus::read(&self.store, &self.account)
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
        validate_device_name(device_name)?;
        let page = callback_copy.into_page()?;
        let open_browser = matches!(source, CommandSource::Native);
        self.account
            .start(Arc::clone(&self.store), page, open_browser, sink)
            .await
    }

    pub(crate) fn noexp_sign_in_cancel(&self, login_id: &str) {
        self.account.cancel(login_id);
    }

    pub(crate) async fn open_noexp_page(&self, page: GatewayPage) -> AppResult<()> {
        drivers::open_https_url(&page.url()).await
    }
}
