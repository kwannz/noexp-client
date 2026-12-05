// 职责：组合已有 OAuth 网关、真实服务和独立 Chromium，观察账户交互。
// 边界与依赖：仅替代外部账户网关，客户端与前端均使用本轮生产构建。
// 核心不变量：不打开用户浏览器，不写真实账户；每个场景独立会话与清理。
import assert from "node:assert/strict";
import path from "node:path";
import { writeFile, copyFile, mkdir } from "node:fs/promises";
import { startAccountAndModelGateway } from "../../../tests/helpers/accountGateway.mjs";
import { cleanupResources } from "../../../tests/helpers/cleanup.mjs";
import { chromiumExecutable, startTestChromium, until, clickButton } from "../../../tests/helpers/chromium.mjs";
import { startServer } from "../../lib/server.mjs";
import { connect } from "../../lib/client.mjs";
import { navigate, clickElement } from "../../app-eval/fixture.mjs";
import { record } from "./execution.mjs";

export { until, clickButton, clickElement };
export async function capture(ctx, page, label) {
  const { data } = await page.call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  await writeFile(path.join(ctx.dir, `${label}.png`), Buffer.from(data, "base64"));
  const screenshots = process.env.NOEXP_GTM_SCREENSHOT_DIR;
  if (screenshots) {
    await mkdir(screenshots, { recursive: true });
    await copyFile(path.join(ctx.dir, `${label}.png`), path.join(screenshots, `${ctx.id}-${label}.png`));
  }
  return `${ctx.relative}/${label}.png`;
}
export async function withAccount(ctx, run) {
  const cleanups = [];
  let failure, result;
  try {
    const peer = await startAccountAndModelGateway({ after: fn => cleanups.push(fn) });
    const server = await startServer({ binary: process.env.NOEXP_SERVER_BIN, dataDir: path.join(ctx.scratch, "account"),
      distDir: process.env.NOEXP_TEST_DIST_DIR, gatewayPort: peer.port });
    cleanups.push(() => server.stop());
    const client = await connect(server, null);
    cleanups.push(() => client.close());
    const browser = await startTestChromium(chromiumExecutable(), path.join(ctx.scratch, "chromium"));
    cleanups.push(() => browser.stop());
    const page = await browser.open("about:blank");
    await page.call("Runtime.enable"); await page.call("Page.enable"); await page.call("Network.enable");
    const errors = [];
    page.on("Runtime.exceptionThrown", event => errors.push(event.exceptionDetails.text));
    const app = { peer, client, page, server };
    await navigate(app);
    result = await run(app);
    assert.deepEqual(errors, []);
  } catch (error) { failure = error; }
  await cleanupResources(cleanups.reverse(), failure);
  return result;
}
export async function authorization(page) {
  await clickElement(page, '[data-testid="home-sign-in-btn"]');
  return until(() => page.evaluate(`document.querySelector('[data-testid="home-account-hero"] a[href*="/oauth/mcp/authorize"]')?.href`), "OAuth authorization URL");
}
export async function login(app) {
  const url = await authorization(app.page);
  assert.equal((await fetch(url)).status, 200);
  await until(() => app.page.evaluate(`document.querySelector('[data-testid="topnav-balance-pill"]')?.dataset.balanceState === 'balance_low'`), "bootstrap and low balance", 15000);
}
export async function signedOut(ctx) {
  return withAccount(ctx, async app => {
    const observations = [];
    for (const viewport of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
      await navigate(app, "en", "/", viewport);
      await until(() => app.page.evaluate(`!!document.querySelector('[data-account-state="signed_out"]')`), "signed-out hero");
      const state = await app.page.evaluate(`({cards:[...document.querySelectorAll('[data-home-start]')].map(e=>e.dataset.homeStart),
        overflow:document.documentElement.scrollWidth>innerWidth,text:document.body.innerText})`);
      assert.deepEqual(state.cards, ["files", "browser", "computer", "workflow"]);
      assert.equal(state.overflow, false);
      assert.doesNotMatch(state.text, /\b(?:home|account|common|settings)\.[a-zA-Z.]+/);
      observations.push({ viewport, ...state, screenshot: await capture(ctx, app.page, `hero-${viewport.width}`) });
    }
    return { ...await record(ctx, observations, { viewports: 2 }), status: "PASS_LOCAL_CONTRACT",
      evidence: `${ctx.relative}/observations.json；真实 Web 双视口；原生桌面首次登录未测` };
  });
}
export async function oauth(ctx) {
  return withAccount(ctx, async app => {
    const url = new URL(await authorization(app.page));
    assert.equal(url.searchParams.get("code_challenge_method"), "S256");
    assert.ok(url.searchParams.get("state")?.length >= 16);
    assert.ok(url.searchParams.get("code_challenge")?.length >= 43);
    await clickButton(app.page, '[data-testid="home-account-hero"]', "Copy link");
    await until(() => app.page.evaluate(`document.querySelector('[data-testid="home-account-hero"]').innerText.includes('Link copied')`), "authorization URL copied");
    await clickButton(app.page, '[data-testid="home-account-hero"]', "Cancel sign-in");
    await until(() => app.page.evaluate(`!!document.querySelector('[data-account-state="signed_out"]')`), "cancel returns to signed out");
    assert.equal((await app.client.command("noexp_account_status")).signedIn, false);
    await login(app);
    assert.equal((await app.client.command("noexp_account_status")).signedIn, true);
    return record(ctx, { requests: app.peer.state.requests, challengeMethod: "S256", cancelledThenAuthenticated: true }, { requests: app.peer.state.requests.length });
  });
}
export async function balance(ctx) {
  return withAccount(ctx, async app => {
    await login(app);
    const text = await app.page.evaluate(`document.querySelector('[data-testid="topnav-balance-pill"]').innerText`);
    assert.match(text, /0\.42/);
    const summary = await app.client.command("noexp_account_refresh");
    assert.equal(summary.appGroup.name, "NOEXP Standard");
    assert.equal(await app.page.evaluate(`document.querySelector('[data-testid="topnav-balance-pill"]').dataset.balanceState`), "balance_low");
    return record(ctx, { pill: text, summary, observedBalance: app.peer.state.balance, threshold: app.peer.state.lowBalanceThreshold }, { balance: app.peer.state.balance });
  });
}
export async function focusBalance(ctx) {
  return withAccount(ctx, async app => {
    await login(app);
    const before = app.peer.state.summaryFetches;
    app.peer.state.balance = 12.5;
    await app.page.evaluate(`for(let i=0;i<10;i++) { window.dispatchEvent(new Event('blur')); window.dispatchEvent(new Event('focus')); }`);
    await until(() => app.page.evaluate(`document.querySelector('[data-testid="topnav-balance-amount"]')?.innerText.includes('12.5')`), "focus refresh displays changed balance", 10000);
    const calls = app.peer.state.summaryFetches - before;
    assert.equal(calls, 1, "focus burst must coalesce into one account fetch");
    return record(ctx, { before, after: app.peer.state.summaryFetches, balance: app.peer.state.balance }, { refreshes: calls });
  });
}
export async function topUp(ctx) {
  return withAccount(ctx, async app => {
    await login(app);
    const links = await app.page.evaluate(`Array.from(document.querySelectorAll('a[href]'),e=>e.href).filter(h=>h.includes('/purchase'))`);
    const minimumHint = await app.page.evaluate(`Array.from(document.querySelectorAll('[title]'), e => e.title).find(t => t.includes('$5.00'))`);
    assert.match(minimumHint, /\$5\.00 minimum/);
    assert.ok(links.length);
    for (const href of links) { const url = new URL(href); assert.equal(url.origin, "https://ai.noexp.net"); assert.equal(url.pathname, "/purchase"); assert.equal(url.search, ""); }
    return { ...await record(ctx, { links, minimumHint, gatewayMinimum: "未测：$5 支付金额门槛属于 sub2api，未访问真实支付网关" }, { links: links.length }), status: "PASS_LOCAL_CONTRACT" };
  });
}
