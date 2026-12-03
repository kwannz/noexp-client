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
    builder
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .redirect(Policy::custom(|redirect| {
            if redirect.previous().len() >= 10 || !secure_url(redirect.url()) {
                redirect.error("Unsafe update redirect or too many redirects")
            } else {
                redirect.follow()
            }
        }))
}
