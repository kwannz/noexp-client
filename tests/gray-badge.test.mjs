// NC-CL-01 / ADR-016: the gray marker comes from the real server's `get_config`. The official
// server build never shows it; a server built with `--features gray` always does, in all three
// languages, next to the gateway host it really talks to.
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

const LOCALES = [
  ["en", "Gray", "Gray build: test gateway pro.noexp.net"],
  ["zh-CN", "灰度版", "灰度版：连接测试网关 pro.noexp.net"],
  ["zh-TW", "灰度版", "灰度版：連線測試閘道 pro.noexp.net"],
];

async function realConfig(t, binary) {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-gray-badge-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist, "index.html"), "<!doctype html><title>Gray badge test</title>");
  const server = await startServer({ binary, dataDir: path.join(scratch, "data"), distDir: dist });
  deferCleanup(t, () => server.stop());
  const client = new ShellClient(server.port);
  deferCleanup(t, () => client.close());
  await client.openSession();
  return client.command("get_config");
}

async function renderTopNav(t, config) {
  await mkdir(".test-cache", { recursive: true });
  const bundle = await mkdtemp(path.resolve(".test-cache/gray-badge-"));
  deferCleanup(t, () => rm(bundle, { recursive: true, force: true }));
  const { I18nProvider, TopNav } = await bundleHarness(bundle, "gray-badge", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { TopNav } from "@/app/TopNav";',
  ], { liveZustand: true });
  const props = {
    sidebarOpen: true, onToggleSidebar: () => {}, activeModelId: config.defaultModel, activeModel: null,
    modelPaletteOpen: false, onToggleModelPalette: () => {}, budget: null, budgetOpen: false,
    onToggleBudgetDrawer: () => {}, onToggleDiagnostics: () => {}, splitOpen: false, splitTab: "browser",
    hasReadyArtifact: false, onToggleSplit: () => {}, config, settingsOpen: false, onToggleSettings: () => {},
    resolvedTheme: "light", onToggleQuickTheme: () => {}, pendingApprovalCount: 0,
    gatewayConnected: true, hasMessages: true,
  };
  return (locale) => renderToStaticMarkup(
    React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(TopNav, props)));
}

test("[NC-CL-01] the official server build reports the official gateway and TopNav shows no gray marker", async (t) => {
  const config = await realConfig(t, serverBinary().path);
  assert.equal(config.gatewayGray, false);
  assert.equal(config.gatewayBaseUrl, "https://ai.noexp.net/v1");
  const render = await renderTopNav(t, config);
  for (const [locale, badge, aria] of LOCALES) {
    const html = render(locale);
    assert.ok(html.includes("ai.noexp.net"), `${locale}: the official host is shown`);
    assert.ok(!html.includes('data-testid="gray-build-badge"'), locale);
    assert.ok(!html.includes(aria), locale);
    if (locale === "en") assert.ok(!html.includes(`>${badge}<`), locale);
  }
});

test("[NC-CL-01] a server built with the gray feature reports the gray gateway and TopNav marks it in words", async (t) => {
  const config = await realConfig(t, serverBinary({ features: ["gray"] }).path);
  assert.equal(config.gatewayGray, true);
  assert.equal(config.gatewayBaseUrl, "https://pro.noexp.net/v1");
  const render = await renderTopNav(t, config);
  for (const [locale, badge, aria] of LOCALES) {
    const html = render(locale);
    const marker = /<span[^>]*data-testid="gray-build-badge"[^>]*>([^<]*)<\/span>/.exec(html);
    assert.ok(marker, `${locale}: the gray marker is rendered`);
    assert.equal(marker[1], badge, locale);
    assert.ok(marker[0].includes(`aria-label="${aria}"`), `${locale}: ${marker[0]}`);
    assert.ok(!html.includes("ai.noexp.net"), `${locale}: the official host is never shown in a gray build`);
  }
});
