//! 职责：网络层统一出口（模型网关 HTTP/WS、环回 `pi` 凭据隔离代理、账户 OAuth、外部 Qdrant 存储、安全出站 DNS 固定与更新传输）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel` 及网络库，对外暴露客户端与协议类型。
//! 核心不变量/约束：共用单一 `ring` rustls CryptoProvider；所有出站域名解析经 `outbound::PinnedResolver` 拦截私网/IMDS/Teredo/站点本地段并固定解析结果。

pub mod account;
pub mod catalog;
pub mod chat_completions;
mod gateway_refusal;
pub mod images;
mod outbound;
pub mod pi_gateway_proxy;
pub mod protocol;
mod proxy;
pub mod qdrant;
mod responses;
pub mod sse;
pub mod support;
#[cfg(feature = "desktop-updates")]
pub mod update_transport;

pub use pi_gateway_proxy::{PiGatewayProxy, PiProxyRunLease, PiProxyRunSpec};
pub use qdrant::{
    qdrant_collection_name, PalaceEndpointResolver, PalaceIdLister, QdrantMemoryStore,
    QdrantPalaceEndpoint,
};
pub use sse::{
    effective_first_byte_timeout, parse_retry_after_header, HttpModelClient,
    DEFAULT_CHUNK_IDLE_TIMEOUT, DEFAULT_FIRST_BYTE_TIMEOUT, MAX_FIRST_BYTE_TIMEOUT,
};

/// Installs the shared `ring` rustls provider once before constructing any `reqwest` 0.13 client
/// with `rustls-no-provider`, matching `tauri-plugin-updater` without pulling in `aws-lc-rs`.
pub(crate) fn ensure_rustls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none()
        && rustls::crypto::ring::default_provider()
            .install_default()
            .is_err()
    {
        tracing::debug!("rustls default CryptoProvider was already installed concurrently");
    }
}
