import test from "node:test";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const ROOT = process.cwd();

test("S-01: preview panel never opens model HTML in a same-origin tab and keeps iframe sandbox isolated", () => {
  const previewFiles = [
    path.join(ROOT, "src/components/SplitWorkspace.tsx"),
    path.join(ROOT, "src/components/workspace/LiveStudioPane.tsx"),
  ];
  const source = previewFiles
    .map((filePath) => fs.readFileSync(filePath, "utf8"))
    .join("\n");

  assert.doesNotMatch(
    source,
    /\bwindow\.open\s*\(/,
    "SplitWorkspace must not open blob/artifact HTML via window.open (same-origin escape)",
  );
  assert.doesNotMatch(
    source,
    /\bhandleOpenInNewTab\b/,
    "handleOpenInNewTab handler must be removed",
  );
  assert.doesNotMatch(
    source,
    /Open in new tab/i,
    "Open in new tab button/tooltip must be removed from preview toolbar",
  );

  const sandboxMatch = source.match(/<iframe[\s\S]*?sandbox="([^"]+)"/);
  assert.ok(sandboxMatch, "Preview iframe must declare an explicit sandbox attribute");
  const sandboxTokens = sandboxMatch[1].split(/\s+/).filter(Boolean);
  assert.ok(
    !sandboxTokens.includes("allow-same-origin"),
    "Preview iframe sandbox must never include allow-same-origin",
  );
  assert.ok(
    !sandboxTokens.includes("allow-top-navigation"),
    "Preview iframe sandbox must never include allow-top-navigation",
  );
  assert.ok(
    !sandboxTokens.includes("allow-popups"),
    "Preview iframe sandbox must never include allow-popups",
  );
  assert.deepEqual(
    sandboxTokens,
    ["allow-scripts"],
    "Preview iframe sandbox must be restricted to allow-scripts only",
  );
  assert.doesNotMatch(
    source,
    /\bsrcDoc=/,
    "Preview iframe must load the isolated sandbox host URL instead of about:srcdoc",
  );
  assert.match(
    source,
    /getPreviewSandboxUrl/,
    "Preview iframe must resolve its isolated sandbox host via getPreviewSandboxUrl()",
  );
  assert.match(
    source,
    /noexp-preview-render/,
    "Preview pane must deliver compiled HTML via noexp-preview-render postMessage",
  );
});

test("S-02: Tauri config defines a strict non-null CSP without unsafe script execution", () => {
  const confPath = path.join(ROOT, "crates/desktop/tauri.conf.json");
  const conf = JSON.parse(fs.readFileSync(confPath, "utf8"));
  const csp = conf?.app?.security?.csp;

  assert.equal(typeof csp, "string", "app.security.csp must be a non-null CSP string");
  assert.ok(csp.trim().length > 0, "app.security.csp must not be empty");

  const directives = new Map();
  for (const part of csp.split(";")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const [name, ...values] = trimmed.split(/\s+/);
    directives.set(name.toLowerCase(), values);
  }

  assert.deepEqual(directives.get("default-src"), ["'self'"], "default-src must be 'self'");
  assert.deepEqual(directives.get("object-src"), ["'none'"], "object-src must be 'none'");
  assert.deepEqual(directives.get("base-uri"), ["'self'"], "base-uri must be 'self'");
  assert.ok(
    !directives.has("frame-ancestors"),
    "CSP injected via <meta> by Tauri v2 must not include invalid directive frame-ancestors",
  );

  const scriptSrc = directives.get("script-src") ?? [];
  assert.ok(scriptSrc.includes("'self'"), "script-src must include 'self'");
  assert.ok(
    !scriptSrc.includes("'unsafe-inline'"),
    "script-src must not allow 'unsafe-inline'",
  );
  assert.ok(
    !scriptSrc.includes("'unsafe-eval'"),
    "script-src must not allow 'unsafe-eval'",
  );
  assert.ok(!scriptSrc.includes("*"), "script-src must not allow wildcard *");

  // Verify the static inline theme-init script in index.html has its exact SHA-256 hash allowlisted
  const indexHtml = fs.readFileSync(path.join(ROOT, "index.html"), "utf8");
  const inlineScripts = [...indexHtml.matchAll(/<script(?:\s[^>]*)?>([\s\S]*?)<\/script>/gi)]
    .filter((m) => !/\bsrc=/i.test(m[0]))
    .map((m) => m[1]);
  assert.ok(inlineScripts.length > 0, "Expected static inline theme script in index.html");
  for (const body of inlineScripts) {
    const hash = crypto.createHash("sha256").update(body, "utf8").digest("base64");
    assert.ok(
      scriptSrc.includes(`'sha256-${hash}'`),
      `script-src must include exact hash 'sha256-${hash}' for index.html inline script`,
    );
  }

  const connectSrc = directives.get("connect-src") ?? [];
  assert.ok(connectSrc.includes("'self'"), "connect-src must include 'self'");
  assert.ok(connectSrc.includes("ipc:"), "connect-src must include ipc: for Tauri IPC");

  const imgSrc = directives.get("img-src") ?? [];
  assert.ok(
    imgSrc.includes("'self'") &&
      imgSrc.includes("asset:") &&
      imgSrc.includes("http://asset.localhost") &&
      imgSrc.includes("data:") &&
      imgSrc.includes("blob:"),
    "img-src must allow 'self', Tauri asset protocol (asset:, http://asset.localhost), data:, and blob:",
  );
});

test("S-05: vite.config.ts does not expose an open /api/gateway-proxy forwarding middleware", () => {
  const viteConfig = fs.readFileSync(path.join(ROOT, "vite.config.ts"), "utf8");
  assert.doesNotMatch(
    viteConfig,
    /\/api\/gateway-proxy|prismGatewayProxyPlugin|createGatewayProxyMiddleware/,
    "vite.config.ts must not include the removed /api/gateway-proxy forwarding middleware",
  );
  assert.doesNotMatch(
    viteConfig,
    /host:\s*["']0\.0\.0\.0["']/,
    "vite dev/preview server must bind to loopback (127.0.0.1), not 0.0.0.0",
  );
});

