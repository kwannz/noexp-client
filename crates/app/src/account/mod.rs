//! NOEXP account surfaces shared by both shells. The gateway page paths are computed here once,
//! from this build's gateway origin, and reach the UI through `noexp_account_status`.

mod dto;
mod service;

pub(crate) use dto::validate_device_name;
pub use dto::{CallbackCopy, PendingSignIn, SignInStarted};
pub(crate) use service::AccountService;

use kernel::{AppResult, GATEWAY_ORIGIN};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A page of this build's NOEXP gateway that the app links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GatewayPage {
    /// Top-up and subscription page.
    Purchase,
}

impl GatewayPage {
    fn path(self) -> &'static str {
        match self {
            GatewayPage::Purchase => "/purchase",
        }
    }

    /// The page's absolute URL on this build's gateway.
    pub fn url(self) -> String {
        format!("{GATEWAY_ORIGIN}{}", self.path())
    }
}

/// Absolute URLs of the gateway pages, for the Web shell's links.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountPages {
    pub purchase: String,
}

/// What the account section shows, read without any network request.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    /// A sign-in (refresh token) is saved in this build's slot.
    pub signed_in: bool,
    /// The sign-in waiting for the browser, if any.
    pub login_pending: Option<PendingSignIn>,
    /// A gateway key is saved for this build.
    pub has_api_key: bool,
    /// This computer's host name as a device-name suggestion; `null` when there is none.
    pub suggested_device_name: Option<String>,
    pub pages: AccountPages,
}

impl AccountStatus {
    pub(crate) fn read(store: &store::SqliteStore, account: &AccountService) -> AppResult<Self> {
        Ok(Self {
            signed_in: store.gateway_sign_in()?.is_some(),
            login_pending: account.pending_sign_in(),
            has_api_key: store.get_config()?.has_api_key,
            suggested_device_name: drivers::suggested_device_name(),
            pages: AccountPages {
                purchase: GatewayPage::Purchase.url(),
            },
        })
    }
}
