pub const PREVIEW_SCHEME: &str = "noexp-preview";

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
