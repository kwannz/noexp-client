// 职责：验证真实凭据保存路径与设置面板的三语显示。
// 边界与依赖：启动隔离服务端并使用临时 SQLite 和密钥文件，执行生产设置组件。
// 核心不变量：凭据仅保留脱敏提示，文件为受限普通文件，非法输入不能保存。
import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { lstat, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("settings describes a real file-backed gateway credential in all three locales", async (t) => {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-settings-key-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist,"index.html"), "<!doctype html><title>Settings test</title>");
  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir: dist });
  deferCleanup(t, () => server.stop());
  const client = new ShellClient(server.port);
  await client.openSession();
  const original = await client.command("get_config");
  const marker = randomUUID();
  await client.command("save_config", { config: { ...original, apiKey: marker } });
  const config = await client.command("get_config");
  assert.equal(config.hasApiKey, true);
  assert.equal(config.keychainDegraded, false);
  const secret = await lstat(path.join(scratch, "data/.noexp_secret"));
  assert.equal(secret.isFile(), true);
  assert.equal(secret.mode & 0o7777, 0o600);
  assert.ok(config.apiKeyHint);
  assert.equal(config.apiKey, "");

  await mkdir(".test-cache", { recursive: true });
  const bundle = await mkdtemp(path.resolve(".test-cache/settings-key-"));
  deferCleanup(t, () => rm(bundle, { recursive: true, force: true }));
  const { I18nProvider, SettingsDrawer } = await bundleHarness(bundle, "settings-key", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { SettingsDrawer } from "@/features/settings/SettingsDrawer";',
  ]);
  for (const [locale, saved, file] of [
    ["en", "Saved securely", "On Unix, permissions are 0600 (owner-only)"],
    ["zh-CN", "已安全保存", "Unix 系统上仅文件所有者可读写（0600）"],
    ["zh-TW", "已安全儲存", "Unix 系統上僅檔案擁有者可讀寫（0600）"],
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

test("[UX-KEY-1] a pasted paragraph is refused by the real save path and Settings says why in all three locales", async (t) => {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-settings-key-shape-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist, "index.html"), "<!doctype html><title>Settings test</title>");
  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir: dist });
  deferCleanup(t, () => server.stop());
  const client = new ShellClient(server.port);
  await client.openSession();
  const original = await client.command("get_config");
  const key = `sk-${"0123456789abcdef".repeat(4)}`;
  const pasted = `${key}\n\nUse this key for the NOEXP gateway.\n${"Pasted notes. ".repeat(30)}`;
  const refused = await client.commandRaw("save_config", { config: { ...original, apiKey: pasted } });
  assert.equal(refused.status, 400);
  assert.equal(refused.json.code, "CFG-002");
  const after = await client.command("get_config");
  assert.equal(after.hasApiKey, false, "nothing was saved");
  const tooLong = await client.commandRaw("save_config", { config: { ...original, apiKey: "k".repeat(300) } });
  assert.equal(tooLong.json.code, "CFG-003");

  await mkdir(".test-cache", { recursive: true });
  const bundle = await mkdtemp(path.resolve(".test-cache/settings-key-shape-"));
  deferCleanup(t, () => rm(bundle, { recursive: true, force: true }));
  const { I18nProvider, SaveErrorNotice } = await bundleHarness(bundle, "settings-key-shape", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { SaveErrorNotice } from "@/features/settings/SaveErrorNotice";',
  ]);
  for (const [locale, why, nothing, long] of [
    ["en", "spaces or line breaks", "Nothing was saved.", "longer than a key can be"],
    ["zh-CN", "空格或换行", "未保存任何内容。", "超过了密钥可能的长度"],
    ["zh-TW", "空格或換行", "未儲存任何內容。", "超過了金鑰可能的長度"],
  ]) {
    const render = (error) => renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale },
      React.createElement(SaveErrorNotice, { error })));
    const html = render(refused.json);
    assert.match(html, /role="alert"/, locale);
    assert.ok(html.includes(why) && html.includes(nothing) && html.includes("CFG-002"), `${locale}: ${html}`);
    assert.ok(!html.includes(key), `${locale}: the refused value is not echoed`);
    assert.ok(render(tooLong.json).includes(long), locale);
  }
});
