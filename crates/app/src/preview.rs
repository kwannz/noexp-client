/// Strict sandbox Content-Security-Policy shared identically by `desktop` (`noexp-preview`)
/// and `server` (`/__preview_sandbox`) preview sandbox hosts (Rule 5).
pub const PREVIEW_SANDBOX_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' https:; style-src 'unsafe-inline' https:; img-src data: blob: https:; font-src data: https:; connect-src 'none'";

/// Minimal isolated sandbox host document shared identically by `desktop` and `server` shells.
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
        window.parent.postMessage({ __noexpPreviewHost: true, type: "ready" }, "*");
      } catch (_) {}
    })();
  </script>
</body>
</html>
"#;
