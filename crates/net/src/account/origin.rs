//! The one NOEXP gateway origin a client talks to: this build's `kernel::GATEWAY_ORIGIN`, or, in
//! a test-gateway build under test mode, the loopback protocol peer that stands in for it. Every
//! gateway URL (the `/v1` model API, OAuth discovery, `/api/v1/client/*`) is derived from here.
use reqwest::Url;

#[derive(Debug, Clone)]
pub struct GatewayOrigin {
    /// `scheme://host[:port]`, no trailing slash.
    origin: String,
    /// The model API base, `<origin>/v1`.
    models: String,
    /// The loopback test peer: plain http on 127.0.0.1 is accepted.
    loopback: bool,
}

impl GatewayOrigin {
    pub(crate) fn production() -> Self {
        Self {
            origin: kernel::GATEWAY_ORIGIN.to_string(),
            models: kernel::DEFAULT_GATEWAY_URL.to_string(),
            loopback: false,
        }
    }

    #[cfg(any(test, feature = "test-gateway"))]
    pub(crate) fn loopback(address: std::net::SocketAddr) -> Self {
        let origin = format!("http://{address}");
        Self {
            models: format!("{origin}/v1"),
            origin,
            loopback: true,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.origin
    }

    pub(crate) fn models_base(&self) -> &str {
        &self.models
    }

    #[cfg(any(test, feature = "test-gateway"))]
    pub(crate) fn is_loopback(&self) -> bool {
        self.loopback
    }

    /// `<origin><path>`; `path` starts with `/`.
    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    /// True when `url` is on exactly this origin: same scheme, host and port, no user
    /// information. Only the loopback test peer is reached over plain http.
    pub(crate) fn owns(&self, url: &Url) -> bool {
        let Ok(own) = Url::parse(&self.origin) else {
            return false;
        };
        let scheme_ok = url.scheme() == "https" || (self.loopback && url.scheme() == "http");
        scheme_ok
            && url.scheme() == own.scheme()
            && url.username().is_empty()
            && url.password().is_none()
            && url.host_str() == own.host_str()
            && url.port_or_known_default() == own.port_or_known_default()
    }
}
