pub use app::{PREVIEW_SANDBOX_CSP, PREVIEW_SANDBOX_HTML};

pub const PREVIEW_SCHEME: &str = "noexp-preview";

pub fn build_preview_sandbox_response() -> tauri::http::Response<Vec<u8>> {
    match tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Content-Security-Policy", PREVIEW_SANDBOX_CSP)
        .header("Referrer-Policy", "no-referrer")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(PREVIEW_SANDBOX_HTML.as_bytes().to_vec())
    {
        Ok(resp) => resp,
        Err(_) => {
            let mut resp = tauri::http::Response::new(Vec::new());
            *resp.status_mut() = tauri::http::StatusCode::INTERNAL_SERVER_ERROR;
            resp
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_preview_protocol_response_sets_strict_sandbox_csp_and_render_listener() {
        let resp = build_preview_sandbox_response();
        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.headers()
                .get("Content-Type")
                .and_then(|v| v.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        let csp = resp
            .headers()
            .get("Content-Security-Policy")
            .and_then(|v| v.to_str().ok())
            .expect("CSP header must be present");
        assert_eq!(csp, PREVIEW_SANDBOX_CSP);
        assert!(csp.contains("sandbox allow-scripts"));
        assert!(!csp.contains("allow-same-origin"));
        assert!(csp.contains("connect-src 'none'"));

        let body = String::from_utf8(resp.into_body()).expect("utf8 html");
        assert!(body.contains("noexp-preview-render"));
        assert!(body.contains("ev.source !== window.parent"));
    }
}
