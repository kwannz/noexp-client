//! Public account data shared by the HTTP adapter and both UI shells (NC-CL-07).
//! No token or API key belongs in these types. Only /client/account supplies these values.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const ACCOUNT_SIGN_IN_REQUIRED: &str = "ACC-006";
pub const ACCOUNT_SAVE_FAILED: &str = "ACC-037";

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub balance: f64,
    pub currency: String,
    #[serde(alias = "low_balance_threshold")]
    pub low_balance_threshold: Option<f64>,
    pub month: AccountMonth,
    #[serde(alias = "beta_credit")]
    pub beta_credit: AccountBetaCredit,
    #[serde(alias = "app_group")]
    pub app_group: Option<AccountGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountMonth {
    pub start: String,
    pub end: String,
    pub timezone: String,
    #[serde(alias = "as_of")]
    pub as_of: String,
    #[ts(type = "number")]
    pub requests: u64,
    #[ts(type = "number")]
    #[serde(alias = "total_tokens")]
    pub total_tokens: u64,
    pub cost: f64,
    #[serde(alias = "actual_cost")]
    pub actual_cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountBetaCredit {
    pub status: String,
    pub amount: Option<f64>,
    #[serde(alias = "granted_at")]
    pub granted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountGroup {
    #[ts(type = "number")]
    pub id: u64,
    pub name: String,
}
