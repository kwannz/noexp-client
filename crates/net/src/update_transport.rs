//! 职责：桌面自动更新器的 HTTPS 传输配置（严格 HTTPS、安全重定向上限与出站 DNS 私网拦截）。
//! 边界与依赖：归属 `crates/net`（仅 `desktop-updates` feature 启用），依赖 `reqwest` 与 `crate::outbound`。
//! 核心不变量/约束：仅允许无凭据/无锚点的 `https://` 地址，最多跟随 10 次安全重定向，且所有解析 IP 经 `PinnedResolver` 拦截私网/IMDS/Teredo/站点本地段。

use reqwest::{redirect::Policy, ClientBuilder, Url};
use std::time::Duration;

pub fn secure_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

pub fn transport(builder: ClientBuilder) -> ClientBuilder {
    crate::ensure_rustls_provider();
    let resolver =
        crate::outbound::PinnedResolver::new(crate::outbound::system_dns_lookup(), false);
    builder
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .dns_resolver(resolver)
        .redirect(Policy::custom(|redirect| {
            if redirect.previous().len() >= 10 || !secure_url(redirect.url()) {
                redirect.error("Unsafe update redirect or too many redirects")
            } else {
                redirect.follow()
            }
        }))
}
