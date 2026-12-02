//! Account commands (EXT-OPEN-01): the account status read and the desktop's gateway page launcher.

use kernel::AppResult;

use crate::account::{AccountStatus, GatewayPage};
use crate::AppContext;

impl AppContext {
    pub(crate) fn noexp_account_status(&self) -> AccountStatus {
        AccountStatus::read()
    }

    pub(crate) async fn open_noexp_page(&self, page: GatewayPage) -> AppResult<()> {
        drivers::open_https_url(&page.url()).await
    }
}
