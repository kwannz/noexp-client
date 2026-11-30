use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

pub const PREVIEW_SANDBOX_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob: https:; font-src data: https:; connect-src 'none'";

pub const PREVIEW_SANDBOX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>noexp Preview Sandbox</title>
  <style>
    html, body { margin: 0; padding: 0; width: 100%; height: 100%; background: transparent; }
  </style>
</head>
<body>
  <script>
    (function () {
      function onMessage(ev) {
        if (ev.source !== window.parent) return;
        var data = ev && ev.data;
        if (!data || typeof data !== "object") return;
        if (data.type === "noexp-preview-render" && typeof data.html === "string") {
          document.open();
          document.write(data.html);
          document.close();
          window.addEventListener("message", onMessage);
        }
      }
      window.addEventListener("message", onMessage);
      try {
        window.parent.postMessage({ type: "noexp-preview-ready" }, "*");
        window.parent.postMessage({ __prismSandbox: true, type: "sandbox-ready" }, "*");
      } catch (_) {}
    })();
  </script>
</body>
</html>
"#;

pub async fn preview_sandbox_handler() -> Response {
    let mut resp = (StatusCode::OK, PREVIEW_SANDBOX_HTML).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(PREVIEW_SANDBOX_CSP),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}
