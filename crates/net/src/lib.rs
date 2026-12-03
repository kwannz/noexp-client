pub mod account;
pub mod catalog;
mod gateway_refusal;
pub mod protocol;
pub mod qdrant;
mod responses;
pub mod sse;
#[cfg(feature = "desktop-updates")]
pub mod update_transport;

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
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        if rustls::crypto::ring::default_provider()
            .install_default()
            .is_err()
        {
            tracing::debug!("rustls default CryptoProvider was already installed concurrently");
        }
    }
}
