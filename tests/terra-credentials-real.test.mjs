import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("settings describes a real file-backed gateway credential in all three locales", async (t) => {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-settings-key-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist,"index.html"), "<!doctype html><title>Settings test</title>");
  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir: dist });
  t.after(() => server.stop());
  const client = new ShellClient(server.port);
  await client.exchange(server.bootstrapToken);
  const original = await client.command("get_config");
  const marker = randomUUID();
  await client.command("save_config", { config: { ...original, apiKey: marker } });
  const config = await client.command("get_config");
  assert.equal(config.hasApiKey, true);
  assert.equal(config.keychainDegraded, true);
  assert.ok(config.apiKeyHint);
  assert.equal(config.apiKey, "");

  await mkdir(".test-cache", { recursive: true });
  const bundle = await mkdtemp(path.resolve(".test-cache/settings-key-"));
  t.after(() => rm(bundle, { recursive: true, force: true }));
  const { I18nProvider, SettingsDrawer } = await bundleHarness(bundle, "settings-key", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { SettingsDrawer } from "@/features/settings/SettingsDrawer";',
  ]);
  for (const [locale, saved, file] of [
    ["en", "Saved securely", "restricted local file"],
    ["zh-CN", "已安全保存", "受限本地文件"],
    ["zh-TW", "已安全儲存", "受限本機檔案"],
  ]) {
    const html = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(SettingsDrawer, {
      open: true, config, models: [], theme: "dark",
    })));
    assert.ok(html.includes(saved), locale);
    assert.ok(html.includes(file), locale);
    assert.ok(html.includes(config.apiKeyHint), locale);
    assert.ok(!html.includes(marker), locale);
    assert.doesNotMatch(html, /keychain is unavailable|钥匙串不可用|鑰匙圈無法使用/i);
  }
});
