//! 职责：NOEXP 账号状态读取、OAuth 环回登录编排与网关页面跳转统一入口。
//! 边界与依赖：归属 `crates/app::account`，仅依赖 `kernel`、`store::SqliteStore`、`drivers` 与本模块子项。
//! 核心不变量/约束：状态查询不发起网络请求；桌面壳层自动唤起系统浏览器，Web 壳层永不在宿主机器弹浏览器。

mod bootstrap;
mod dto;
mod service;
mod session;

use std::sync::Arc;

pub(crate) use dto::validate_device_name;
pub use dto::{CallbackCopy, PendingSignIn, SignInStarted, SignOutResult};
pub(crate) use service::AccountService;

use kernel::{AppResult, EventSink, GATEWAY_ORIGIN};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::command_registry::CommandSource;
use crate::AppContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GatewayPage {
    Register,
    Purchase,
    Usage,
    Keys,
    Connections,
}

impl GatewayPage {
    fn path(self) -> &'static str {
        match self {
            Self::Register => "/register",
            Self::Purchase => "/purchase",
            Self::Usage => "/usage",
            Self::Keys => "/keys",
            Self::Connections => "/settings/mcp",
        }
    }

    pub fn url(self) -> String {
        format!("{GATEWAY_ORIGIN}{}", self.path())
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountPages {
    pub register: String,
    pub purchase: String,
    pub usage: String,
    pub keys: String,
    pub connections: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub signed_in: bool,
    pub login_pending: Option<PendingSignIn>,
    pub has_api_key: bool,
    pub key_source: Option<String>,
    pub setup_needed: bool,
    pub suggested_device_name: Option<String>,
    pub pages: AccountPages,
}

impl AccountStatus {
    pub(crate) fn read(store: &store::SqliteStore, account: &AccountService) -> AppResult<Self> {
        let signed_in = store.gateway_sign_in()?.is_some();
        let key_source = store.gateway_key_source()?;
        let config = store.get_config()?;
        Ok(Self {
            signed_in,
            setup_needed: signed_in
                && (key_source.as_deref() != Some("app") || !config.has_api_key),
            key_source,
            login_pending: account.pending_sign_in(),
            has_api_key: config.has_api_key,
            suggested_device_name: drivers::suggested_device_name(),
            pages: AccountPages {
                register: GatewayPage::Register.url(),
                purchase: GatewayPage::Purchase.url(),
                usage: GatewayPage::Usage.url(),
                keys: GatewayPage::Keys.url(),
                connections: GatewayPage::Connections.url(),
            },
        })
    }
}

impl AppContext {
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
}
