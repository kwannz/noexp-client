// EXT-OPEN-01: the gateway's purchase page comes from the real server's `noexp_account_status`.
// The Web shell links to it in a new tab with no opener; the desktop shell gets a button (it
// opens the page through the system launcher), and the HTTP shell cannot reach that launcher.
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
  ["en", "NOEXP account", "Top up"],
  ["zh-CN", "NOEXP 账户", "充值"],
  ["zh-TW", "NOEXP 帳戶", "儲值"],
];

async function realShell(t) {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-account-link-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist, "index.html"), "<!doctype html><title>Account link test</title>");
  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir: dist });
  deferCleanup(t, () => server.stop());
  const client = new ShellClient(server.port);
  deferCleanup(t, () => client.close());
  await client.openSession();
  return client;
}

async function renderer(t) {
  await mkdir(".test-cache", { recursive: true });
  const bundle = await mkdtemp(path.resolve(".test-cache/account-link-"));
  deferCleanup(t, () => rm(bundle, { recursive: true, force: true }));
  const { I18nProvider, AccountSection, SaveErrorNotice, initialAccountState } = await bundleHarness(bundle, "account-link", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { AccountSection } from "@/features/settings/AccountSection";',
    'export { SaveErrorNotice } from "@/features/settings/SaveErrorNotice";',
    'export { initialAccountState } from "@/features/settings/accountFlow";',
  ]);
  const wrap = (locale, element) => renderToStaticMarkup(
    React.createElement(I18nProvider, { initialLocale: locale }, element));
  const render = (locale, props) => wrap(locale, React.createElement(AccountSection, { account: { ...initialAccountState(), status: props.status, loadError: props.loadError }, desktop: props.desktop }));
  render.notice = (locale, props) => wrap(locale, React.createElement(SaveErrorNotice, props));
  return render;
}

test("[EXT-OPEN-01] the Web shell links to the gateway's purchase page from the real account status", async (t) => {
  const client = await realShell(t);
  const status = await client.command("noexp_account_status");
  assert.equal(status.pages.purchase, "https://ai.noexp.net/purchase");
  assert.ok(status.suggestedDeviceName === null || status.suggestedDeviceName.trim() === status.suggestedDeviceName);
  await assert.rejects(
    client.command("open_noexp_page", { page: "purchase" }),
    /Unknown command: open_noexp_page/,
    "the HTTP shell never reaches the system launcher",
  );

  const render = await renderer(t);
  for (const [locale, title, purchase] of LOCALES) {
    const web = render(locale, { status, loadError: null, desktop: false });
    assert.ok(web.includes(title), `${locale}: ${web}`);
    const link = /<a [^>]*>([^<]*(?:<[^a][^>]*>[^<]*)*)<\/a>/.exec(web);
    assert.ok(link, `${locale}: the Web shell renders a link`);
    assert.ok(link[0].includes('href="https://ai.noexp.net/purchase"'), link[0]);
    assert.ok(link[0].includes('target="_blank"'), link[0]);
    assert.ok(link[0].includes('rel="noopener noreferrer"'), link[0]);
    assert.ok(link[0].includes(purchase), `${locale}: ${link[0]}`);

    const desktop = render(locale, { status, loadError: null, desktop: true });
    assert.ok(!desktop.includes("<a "), `${locale}: the desktop shell opens the page through the launcher`);
    assert.match(desktop, new RegExp(`<button[^>]*>[^]*${purchase}[^]*</button>`), locale);
  }
});

test("[EXT-OPEN-01] the account section says when the status could not be read and shows no link", async (t) => {
  const render = await renderer(t);
  const loading = render("en", { status: null, loadError: null, desktop: false });
  assert.ok(loading.includes('aria-busy="true"'), loading);
  assert.ok(!loading.includes("<a "), loading);
  const loadError = { code: "SRV-500", class: "transient", message: "server unavailable" };
  const failed = render("en", { status: null, loadError, desktop: false });
  assert.ok(failed.includes('role="alert"'), failed);
  // NC-CL-04: the section reuses the Settings error notice rather than keeping its own copy.
  const notice = render.notice("en", { error: loadError, testId: "account-status-error" });
  assert.ok(notice.includes('data-testid="account-status-error"'), notice);
  assert.ok(failed.includes(notice), `${failed}\n---\n${notice}`);
  assert.ok(
    render.notice("en", { error: loadError }).includes('data-testid="settings-save-error"'),
    "the drawer's save notice keeps its own test id",
  );
  assert.ok(failed.includes("SRV-500"), failed);
  assert.ok(!failed.includes("<a "), failed);
});
