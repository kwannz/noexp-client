import test from "node:test";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build, loadConfigFromFile } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const ROOT = process.cwd();
const outDir = scratchDir("security-hardening");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("S-01: LiveStudioPane renders isolated iframe sandbox (allow-scripts only, no srcDoc, no Open in new tab)", async () => {
  const paneMod = await loadTsModule(
    "src/features/preview/LiveStudioPane.tsx",
    "LiveStudioPane-sec.mjs",
  );
  const artifact = {
    id: "art-1",
    title: "Demo Preview",
    language: "html",
    code: "<h1>Safe</h1>",
  };
  const html = renderToStaticMarkup(
    React.createElement(paneMod.LiveStudioPane, {
      open: true,
      visible: true,
      widthPx: 640,
      isDragging: false,
      isMaximized: false,
      resolvedTheme: "light",
      artifact,
      artifacts: [artifact],
      onErrorCountChange: () => {},
    }),
  );

  assert.doesNotMatch(
    html,
    /Open in new tab/i,
    "Preview toolbar must not render Open in new tab button",
  );
  const sandboxMatch = html.match(/<iframe[^>]*\bsandbox="([^"]+)"/);
  assert.ok(sandboxMatch, "Rendered preview iframe must declare an explicit sandbox attribute");
  const sandboxTokens = sandboxMatch[1].split(/\s+/).filter(Boolean);
  assert.deepEqual(
    sandboxTokens,
    ["allow-scripts"],
    "Preview iframe sandbox must be restricted to allow-scripts only",
  );
  assert.doesNotMatch(
    html,
    /<iframe[^>]*\bsrcdoc=/i,
    "Preview iframe must load isolated sandbox host URL instead of about:srcdoc",
  );
  assert.match(
    html,
    /<iframe[^>]*\bsrc="\/__preview_sandbox"/,
    "Preview iframe must target isolated preview sandbox endpoint",
  );
  assert.deepEqual(paneMod.createPreviewRenderMessage("<h1>Hi</h1>"), {
    type: "noexp-preview-render",
    html: "<h1>Hi</h1>",
  });
});

test("S-02: Tauri config defines a strict non-null CSP without unsafe script execution", () => {
  const conf = JSON.parse(
    fs.readFileSync(path.join(ROOT, "crates/desktop/tauri.conf.json"), "utf8"),
  );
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

test("S-05: loaded Vite config binds loopback only and registers no /api/gateway-proxy middleware", async () => {
  const loaded = await loadConfigFromFile(
    { command: "serve", mode: "development" },
    path.join(ROOT, "vite.config.ts"),
    ROOT,
  );
  assert.ok(loaded?.config, "vite.config.ts must load cleanly");
  const cfg = loaded.config;
  assert.notEqual(
    cfg.server?.host,
    "0.0.0.0",
    "vite dev server must bind loopback, never 0.0.0.0",
  );
  assert.notEqual(
    cfg.preview?.host,
    "0.0.0.0",
    "vite preview server must bind loopback, never 0.0.0.0",
  );
  const pluginNames = (cfg.plugins ?? [])
    .flat()
    .map((p) => (p && typeof p === "object" && "name" in p ? String(p.name) : ""));
  for (const name of pluginNames) {
    assert.doesNotMatch(
      name,
      /gateway-proxy|prism/i,
      `vite.config.ts must not register removed gateway-proxy plugin (${name})`,
    );
  }
});
