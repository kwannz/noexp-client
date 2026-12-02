import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

await mkdir(".test-cache", { recursive: true });
const dir = await mkdtemp(path.resolve(".test-cache/account-settings-"));
const { initialAccountState, reduceAccount, canSignInHere, AccountOverview, I18nProvider, AccountSection, describeAppError, createTranslator } = await bundleHarness(dir, "account-settings", [
  'export { initialAccountState, reduceAccount, canSignInHere } from "@/features/settings/accountFlow";',
  'export { AccountOverview } from "@/features/settings/AccountOverview";',
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
  'export { AccountSection } from "@/features/settings/AccountSection";',
  'export { describeAppError } from "@/core/errors";',
]);
test.after(() => rm(dir, { recursive: true, force: true }));

const summary = {
  balance: 1.125, currency: "USD", lowBalanceThreshold: 2,
  month: { start: "2026-12-01T00:00:00+08:00", end: "2027-01-01T00:00:00+08:00", timezone: "Asia/Shanghai", asOf: "2026-12-02T10:11:12+08:00", requests: 0, totalTokens: 0, cost: 8, actualCost: 3.125 },
  betaCredit: { status: "disabled", amount: null, grantedAt: null }, appGroup: null,
};
const status = { signedIn: true, loginPending: null, hasApiKey: true, keySource: "app", suggestedDeviceName: "Mac", pages: { purchase: "https://ai.noexp.net/purchase", keys: "https://ai.noexp.net/keys", connections: "https://ai.noexp.net/mcp" } };

test("[NC-CL-09-NATIVE-OPEN] desktop reopens authorization with a button; Web retains its browser link", () => {
  let state = reduceAccount(initialAccountState(), { type: "status", generation: 0, status: { ...status, signedIn: false } });
  state = reduceAccount(state, { type: "started", started: { loginId: "pending", authorizeUrl: "https://ai.noexp.net/authorize", opened: false, expiresAt: "2026-12-03T10:16:12Z" } });
  const render = (account, desktop) => renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: "en" }, React.createElement(AccountSection, { account, desktop, hostname: "localhost" })));
  const native = render(state, true);
  assert.match(native, /<button[^>]*>Open sign-in page<\/button>/);
  assert.doesNotMatch(native, /<a[^>]*href="https:\/\/ai\.noexp\.net\/authorize"/);
  assert.match(render(state, false), /<a[^>]*href="https:\/\/ai\.noexp\.net\/authorize"[^>]*>Open sign-in page<\/a>/);
  const exchanging = reduceAccount(state, { type: "signIn", event: { loginId: "pending", phase: "exchanging", errorCode: null } });
  assert.match(render(exchanging, true), /<button[^>]*disabled=""[^>]*>Open sign-in page<\/button>/);
  const restored = reduceAccount(initialAccountState(), { type: "status", generation: 0, status: { ...status, signedIn: false, loginPending: { loginId: "pending", expiresAt: "2026-12-03T10:16:12Z", canOpenAuthorizationPage: true } } });
  assert.equal(restored.started, null, "reopening Settings has no cached authorization URL");
  assert.match(render(restored, true), /<button[^>]*>Open sign-in page<\/button>/);
  assert.doesNotMatch(render(restored, false), /Open sign-in page/);
  const consumed = reduceAccount(initialAccountState(), { type: "status", generation: 0, status: { ...restored.status, loginPending: { ...restored.status.loginPending, canOpenAuthorizationPage: false } } });
  assert.match(render(consumed, true), /<button[^>]*disabled=""[^>]*>Open sign-in page<\/button>/);
});

test("[NC-CL-09] refresh failure removes old amounts; sign-out invalidates outstanding responses", () => {
  let state = reduceAccount(initialAccountState(), { type: "status", generation: 0, status });
  state = reduceAccount(state, { type: "refresh" });
  const first = state.generation;
  state = reduceAccount(state, { type: "summary", generation: first, summary });
  assert.equal(state.summary.balance, 1.125);
  state = reduceAccount(state, { type: "refresh" });
  assert.equal(state.summary, null);
  state = reduceAccount(state, { type: "summaryFailed", generation: state.generation, error: { code: "ACC-034" } });
  assert.equal(state.summary, null);
  assert.equal(state.summaryError.code, "ACC-034");
  state = reduceAccount(state, { type: "invalidate" });
  assert.equal(reduceAccount(state, { type: "summary", generation: first, summary }), state);
});

test("[NC-CL-09] late sign-in events cannot replace a newer flow or reopen a terminal flow", () => {
  let state = initialAccountState();
  const started = { loginId: "new", authorizeUrl: "https://ai.noexp.net/authorize", opened: false, expiresAt: "2026-12-02T10:16:12Z" };
  state = reduceAccount(state, { type: "started", started });
  const current = state;
  assert.equal(reduceAccount(state, { type: "signIn", event: { loginId: "old", phase: "done", errorCode: null } }), current);
  state = reduceAccount(state, { type: "signIn", event: { loginId: "new", phase: "cancelled", errorCode: null } });
  assert.equal(state.started, null);
  assert.equal(reduceAccount(state, { type: "signIn", event: { loginId: "new", phase: "waiting_browser", errorCode: null } }), state);
});

test("[NC-CL-09] OAuth runs only on desktop or a browser on this machine", () => {
  assert.equal(canSignInHere(true, "remote.example"), true);
  for (const host of ["127.0.0.1", "[::1]", "::1", "localhost"]) assert.equal(canSignInHere(false, host), true, host);
  for (const host of ["192.168.1.2", "127.0.0.1.evil.test", "localhost.evil.test", "", "0.0.0.0"]) assert.equal(canSignInHere(false, host), false, host);
});

test("[NC-CL-09] summary renders actual charge, zero usage and server threshold in all three languages", () => {
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const html = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(AccountOverview, { summary })));
    assert.match(html, /1\.125/);
    assert.match(html, /3\.125/);
    assert.doesNotMatch(html, /\$8/);
    assert.match(html, /data-testid="account-low-balance"/);
    assert.match(html, /data-testid="account-empty-usage"/);
    const noThreshold = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(AccountOverview, { summary: { ...summary, lowBalanceThreshold: null } })));
    assert.doesNotMatch(noThreshold, /data-testid="account-low-balance"/);
  }
});


test("[NC-CL-09] cancellation, LAN fallback and unavailable discovery remain understandable without credentials", () => {
  for (const [locale, cancelled, unavailable] of [
    ["en", "Sign-in cancelled", "configuration"], ["zh-CN", "已取消登录", "配置"], ["zh-TW", "已取消登入", "設定"],
  ]) {
    const t = createTranslator(locale);
    const error = describeAppError({ code: "ACC-030", message: "upstream diagnostic must not become interface copy" }, t);
    assert.ok(error.summary.includes(unavailable));
    assert.ok(!error.summary.includes("upstream diagnostic"));
    let state = reduceAccount(initialAccountState(), { type: "status", generation: 0, status: { ...status, signedIn: false, setupNeeded: false } });
    state = reduceAccount(state, { type: "started", started: { loginId: "cancel", authorizeUrl: "https://ai.noexp.net/authorize", opened: false, expiresAt: "2026-12-02T10:16:12Z" } });
    state = reduceAccount(state, { type: "signIn", event: { loginId: "cancel", phase: "cancelled", errorCode: null } });
    const markup = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(AccountSection, { account: state, desktop: false, hostname: "192.168.1.5" })));
    assert.ok(markup.includes(cancelled), markup);
    assert.ok(!markup.includes("https://ai.noexp.net/authorize"), markup);
    assert.ok(!markup.includes("<input"), markup);
    assert.ok(markup.includes('role="note"'), markup);
  }
});


test("[NC-CL-09] authoritative status settles a flow completed while Settings was closed", () => {
  let state = reduceAccount(initialAccountState(), { type: "started", started: { loginId: "hidden", authorizeUrl: "https://ai.noexp.net/authorize", opened: false, expiresAt: "2026-12-02T10:16:12Z" } });
  const generation = state.generation;
  state = reduceAccount(state, { type: "status", generation, status });
  assert.equal(state.signIn, null, "no pending flow in backend status must unlock account controls");
  assert.equal(state.started, null, "an expired authorize URL must not remain clickable");
  state = reduceAccount(state, { type: "signIn", event: { loginId: "hidden", phase: "cancelled", errorCode: null } });
  assert.equal(state.signIn.phase, "cancelled", "a terminal event arriving after the status still reports the actual outcome");
  const beforeStart = state.generation;
  state = reduceAccount(state, { type: "started", started: { loginId: "new", authorizeUrl: "https://ai.noexp.net/authorize", opened: false, expiresAt: "2026-12-02T10:16:12Z" } });
  assert.equal(reduceAccount(state, { type: "status", generation: beforeStart, status }), state, "status fetched before a newer sign-in must not clear it");
});

test("[NC-CL-09] signed-out and failed status reads invalidate a still-running summary response", () => {
  const signedIn = reduceAccount(initialAccountState(), { type: "status", generation: 0, status });
  const loading = reduceAccount(signedIn, { type: "refresh" });
  for (const action of [
    { type: "status", generation: loading.generation, status: { ...status, signedIn: false } },
    { type: "statusFailed", generation: loading.generation, error: { code: "SRV-500" } },
    { type: "reset" },
  ]) {
    const invalidated = reduceAccount(loading, action);
    assert.equal(reduceAccount(invalidated, { type: "summary", generation: loading.generation, summary }), invalidated);
    assert.equal(invalidated.summary, null);
    assert.equal(invalidated.refreshing, false);
  }
});

test("[NC-CL-09] a signed-in LAN browser gets no local-only account actions", () => {
  const state = reduceAccount(initialAccountState(), { type: "status", generation: 0, status });
  const markup = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: "en" }, React.createElement(AccountSection, { account: state, desktop: false, hostname: "192.168.1.5" })));
  assert.doesNotMatch(markup, /Refresh balance|Sign out|Set up this device/);
  assert.match(markup, /manually entered API Key/);
});

test("[NC-CL-09] unrecognized timezone cannot crash the page and missing credit amount is not disabled credit", () => {
  const malformedCredit = { ...summary, month: { ...summary.month, timezone: "Gateway/Unknown" }, betaCredit: { status: "granted", amount: null, grantedAt: null } };
  const markup = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: "en" }, React.createElement(AccountOverview, { summary: malformedCredit })));
  assert.match(markup, /Gateway\/Unknown/);
  assert.match(markup, /Beta credit information is unavailable/);
  assert.doesNotMatch(markup, /Beta credit is not enabled/);
});
