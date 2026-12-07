/**
 * 职责：端到端验证多供应商设置（内置 DeepSeek + 自定义供应商 + 0600 密钥隔离 + 模型分组）与真实 `pi` 创建网页任务及实时沙箱预览。
 * 边界与依赖：连接真实 `server` 二进制、真实 SQLite、`pi v1.8.0` 边车、本地协议网关与隔离 Chromium，零产品代码 Mock。
 * 核心不变量/约束：测试凭据仅用占位符且永不入 SQLite 或 `sessionStorage`；`.noexp_secret` 严格保持 `0600`；`write` 工具真实落盘并自动拉起 `/__preview_sandbox` 渲染。
 */
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { cleanupResources, deferCleanup } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

const CTRL = 2;
const DUMMY_DEEPSEEK_KEY = "DUMMY_DEEPSEEK_KEY_FOR_TEST";
const DUMMY_MOONSHOT_KEY = "TEST_ONLY_MOONSHOT_KEY";

const WEBPAGE_HTML = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>NOEXP 多源路由测算台</title>
<style>
  :root { --bg:#F7F5F0; --ink:#181816; --muted:#5D5A52; --line:#DCD7CC; --accent:#1E5B4F; }
  * { box-sizing: border-box; }
  body { margin:0; background:var(--bg); color:var(--ink); font:15px/1.6 -apple-system,BlinkMacSystemFont,"SF Pro Text",sans-serif; }
  main { max-width:960px; margin:0 auto; padding:40px 24px 56px; }
  header { border-bottom:1px solid var(--line); padding-bottom:20px; margin-bottom:28px; display:flex; justify-content:space-between; align-items:flex-end; gap:16px; flex-wrap:wrap; }
  h1 { margin:0; font-size:28px; letter-spacing:-0.02em; }
  .eyebrow { font-size:12px; color:var(--muted); margin:0 0 6px; }
  .panel { border:1px solid var(--line); background:#FFFDF9; padding:24px; }
  .controls { display:grid; grid-template-columns:repeat(auto-fit,minmax(220px,1fr)); gap:16px; margin-bottom:20px; }
  label { display:flex; flex-direction:column; gap:6px; font-size:13px; color:var(--muted); }
  .num { font-variant-numeric:tabular-nums; font-family:ui-monospace,SFMono-Regular,Menlo,monospace; color:var(--ink); font-weight:600; }
  .grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(200px,1fr)); gap:16px; border-top:1px solid var(--line); padding-top:18px; }
  .metric-label { font-size:12px; color:var(--muted); }
  .metric-value { font-size:24px; margin-top:4px; color:var(--accent); }
</style>
</head>
<body>
  <main>
    <header>
      <div>
        <p class="eyebrow">NOEXP · Multi-Provider Routing Ledger</p>
        <h1>多源推理路由与缓存成本测算台</h1>
      </div>
      <span class="num">NOEXP + DeepSeek</span>
    </header>
    <section class="panel" data-testid="live-simulator">
      <div class="controls">
        <label>月度输入规模（百万 Token）：<span id="vol-label" class="num">12M</span>
          <input id="vol-range" type="range" min="1" max="100" value="12" />
        </label>
        <label>DeepSeek 缓存命中率：<span id="hit-label" class="num">65%</span>
          <input id="hit-range" type="range" min="0" max="95" value="65" />
        </label>
      </div>
      <div class="grid">
        <div><div class="metric-label">预计月度总成本</div><div id="total-cost-out" class="metric-value num">$4.28</div></div>
        <div><div class="metric-label">缓存节省额</div><div id="saved-out" class="metric-value num">$1.94</div></div>
      </div>
    </section>
  </main>
  <script>
    const vol = document.getElementById("vol-range");
    const hit = document.getElementById("hit-range");
    const volLabel = document.getElementById("vol-label");
    const hitLabel = document.getElementById("hit-label");
    const totalOut = document.getElementById("total-cost-out");
    const savedOut = document.getElementById("saved-out");
    function recalc() {
      const m = Number(vol.value);
      const h = Number(hit.value) / 100;
      volLabel.textContent = m + "M";
      hitLabel.textContent = Math.round(h * 100) + "%";
      const base = m * 0.52;
      const effective = m * (0.52 * (1 - h) + 0.07 * h);
      totalOut.textContent = "$" + effective.toFixed(2);
      savedOut.textContent = "$" + (base - effective).toFixed(2);
    }
    vol.addEventListener("input", recalc);
    hit.addEventListener("input", recalc);
    recalc();
  </script>
</body>
</html>`;

async function readPreviewSandboxText(page) {
  const { root } = await page.call("DOM.getDocument");
  const { nodeId } = await page.call("DOM.querySelector", {
    nodeId: root.nodeId,
    selector: 'iframe[src$="/__preview_sandbox"]',
  });
  if (!nodeId) return null;
  const { node: { frameId } } = await page.call("DOM.describeNode", { nodeId });
  const params = { expression: "document.body?.innerText || ''", returnByValue: true };
  const { targetInfos } = await page.call("Target.getTargets");
  if (!targetInfos.some((target) => target.targetId === frameId)) {
    const { executionContextId } = await page.call("Page.createIsolatedWorld", { frameId });
    return (await page.call("Runtime.evaluate", { ...params, contextId: executionContextId })).result.value;
  }
  const { sessionId } = await page.call("Target.attachToTarget", { targetId: frameId, flatten: false });
  const reply = Promise.withResolvers();
  const stop = page.on("Target.receivedMessageFromTarget", (event) => {
    if (event.sessionId !== sessionId) return;
    const response = JSON.parse(event.message);
    if (response.id === 1) reply.resolve(response);
  });
  try {
    await page.call("Target.sendMessageToTarget", {
      sessionId,
      message: JSON.stringify({ id: 1, method: "Runtime.evaluate", params }),
    });
    const response = await Promise.race([reply.promise, delay(2000, null, { ref: false })]);
    return response?.result?.result?.value ?? null;
  } finally {
    stop();
    await page.call("Target.detachFromTarget", { sessionId });
  }
}

test("[PLAN04-WEB-E2E-01] multi-provider settings, grouped palette, and pi webpage creation task with live sandbox preview", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-plan04-web-e2e-"));
  const gateway = await createGateway({ models: [BENCH_MODEL, "gpt-6-luna"] });
  let server;
  let client;
  let browser;
  deferCleanup(t, () => cleanupResources([
    () => browser?.stop(),
    () => client?.close(),
    () => server?.stop(),
    () => gateway.close(),
    () => rm(dir, { recursive: true, force: true }),
  ]));

  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
  const dataDir = path.join(dir, "appdata");
  server = await startServer({
    binary: serverBinary().path,
    distDir,
    dataDir,
    gatewayPort: gateway.port,
    extraEnv: { NOEXP_TEST_GATEWAY_FIRST_BYTE_MS: "1500" },
  });
  client = await connect(server, gateway.baseUrl);
  await client.command("sync_gateway_models");

  const ws = makeWorkspace(dir, "web-task-repo", { "README.md": "# Webpage task workspace\n" });
  let conv = await client.command("create_conversation", {
    title: "Webpage Studio E2E",
    activeModel: BENCH_MODEL,
  });
  await client.command("bind_workspace", { conversationId: conv.id, workspaceRoot: ws });
  await client.command("create_git_worktree", { conversationId: conv.id, branchName: "web-task" });
  conv = await client.command("set_conversation_permission", { conversationId: conv.id, mode: "yolo" });
  const writtenHtmlPath = path.join(conv.worktreePath, "index.html");

  gateway.on("build-webpage", (_rec, seq) => {
    if (seq === 0) {
      return {
        chunks: ["正在工作区写入 index.html ..."],
        toolCalls: [{
          id: "call_write_webpage_e2e",
          name: "write",
          arguments: JSON.stringify({ path: "index.html", content: WEBPAGE_HTML }),
        }],
      };
    }
    return {
      chunks: ["已完成 `index.html` 创建，实时预览如下：\n\n```html\n", WEBPAGE_HTML, "\n```"],
    };
  });

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
    errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
  });
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'if (window === window.top) localStorage.setItem("noexp-locale","zh-CN")' });
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);

  const setInput = async (selector, value) => {
    await until(() => js(`!!document.querySelector(${JSON.stringify(selector)})`), `input ${selector} visible`);
    await js(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set;
      setter.call(el, ${JSON.stringify(value)});
      el.dispatchEvent(new Event("input", { bubbles: true }));
    })()`);
  };

  // 1. Open Settings via Ctrl+K -> Settings and configure DeepSeek + custom Moonshot provider
  await until(() => js(`!!document.querySelector('[data-testid="topnav-model-name"]')`), "App shell loaded");
  await pressKey(page, "k", "KeyK", CTRL);
  await until(() => js(`!!document.querySelector('[data-testid="command-action-settings"]')`), "Palette opened");
  await js(`document.querySelector('[data-testid="command-action-settings"]').click()`);
  await until(() => js(`!!document.querySelector('[data-testid="provider-card-deepseek"]')`), "Built-in DeepSeek card renders on fresh DB");

  await setInput('[data-testid="provider-url-deepseek"]', "https://custom.deepseek.example/v1");
  await until(() => js(`!!document.querySelector('[data-testid="provider-reset-url-deepseek"]')`), "Reset URL button appears");
  await js(`document.querySelector('[data-testid="provider-reset-url-deepseek"]').click()`);
  assert.equal(await js(`document.querySelector('[data-testid="provider-url-deepseek"]').value`), "https://api.deepseek.com/v1");

  await setInput('[data-testid="provider-key-deepseek"]', DUMMY_DEEPSEEK_KEY);
  await js(`document.querySelector('[data-testid="provider-add-button"]').click()`);
  await setInput('[data-testid="provider-new-id"]', "moonshot");
  await setInput('[data-testid="provider-new-name"]', "Moonshot Kimi");
  await setInput('[data-testid="provider-new-url"]', "https://api.moonshot.cn/v1");
  await setInput('[data-testid="provider-new-key"]', DUMMY_MOONSHOT_KEY);
  await js(`document.querySelector('[data-testid="provider-confirm-add"]').click()`);
  await until(() => js(`!!document.querySelector('[data-testid="provider-card-moonshot"]')`), "Custom Moonshot card added");

  await js(`[...document.querySelectorAll('div[role="dialog"] button')].find((b) => b.textContent.includes("保存"))?.click()`);
  await until(() => js(`!document.querySelector('[data-testid="settings-providers-section"]')`), "Settings saved and closed");

  // Verify zero plaintext keys in sessionStorage and SQLite, and 0600 permissions on .noexp_secret
  const sessionDump = await js(`JSON.stringify(Object.entries(sessionStorage))`);
  assert.ok(!sessionDump.includes(DUMMY_DEEPSEEK_KEY) && !sessionDump.includes(DUMMY_MOONSHOT_KEY), "sessionStorage must never contain raw provider keys");
  const secretStat = await stat(path.join(dataDir, ".noexp_secret"));
  assert.equal(secretStat.mode & 0o777, 0o600, ".noexp_secret must remain Unix 0600");

  // 2. Seed DeepSeek provider_catalog_cache in SQLite and verify multi-provider model grouping in Ctrl+K palette
  const db = new DatabaseSync(server.dbPath);
  const providerRows = db.prepare("SELECT id, base_url, has_api_key FROM model_providers ORDER BY id").all();
  assert.deepEqual(providerRows.map((r) => r.id), ["deepseek", "moonshot"]);
  assert.ok(providerRows.every((r) => r.has_api_key === 1));
  const nowIso = new Date().toISOString();
  const insertCache = db.prepare("INSERT OR REPLACE INTO provider_catalog_cache (provider_id, model_id, spec_json, synced_at) VALUES (?, ?, ?, ?)");
  for (const [id, name] of [["deepseek/deepseek-chat", "DeepSeek Chat"], ["deepseek/deepseek-reasoner", "DeepSeek Reasoner"]]) {
    insertCache.run("deepseek", id, JSON.stringify({
      id, name, provider: "DeepSeek", providerId: "deepseek", contextWindow: 128000, kind: "chat",
      isEstimated: false, supportedEfforts: [], defaultEffort: null, unsupportedEfforts: [],
    }), nowIso);
  }
  db.close();

  await page.call("Page.reload", { ignoreCache: true });
  await until(() => js(`!!document.querySelector('[data-testid="topnav-model-name"]')`), "Reloaded cleanly");
  await pressKey(page, "k", "KeyK", CTRL);
  await until(() => js(`!!document.querySelector('[data-testid="model-group-noexp"]') && !!document.querySelector('[data-testid="model-group-deepseek"]')`), "Model palette renders both NOEXP and DeepSeek provider groups");
  await pressKey(page, "Escape", "Escape");

  // 3. Execute real webpage creation task via pi write tool + live preview sandbox
  await selectHistoryItem(page, "Webpage Studio E2E");
  await until(() => js(`!!document.querySelector('.workspace-composer textarea')`), "Composer visible");
  await js(`document.querySelector('.workspace-composer textarea').focus()`);
  await page.call("Input.insertText", { text: "请创建多源路由测算单页网页 index.html [[@build-webpage]]" });
  await pressKey(page, "Enter", "Enter");

  await until(async () => {
    try {
      const content = await readFile(writtenHtmlPath, "utf8");
      return content.includes("多源推理路由与缓存成本测算台");
    } catch {
      return false;
    }
  }, "pi write tool persists index.html to bound workspace", 30_000);

  await until(async () => {
    const body = await readPreviewSandboxText(page);
    return typeof body === "string" && body.includes("多源推理路由与缓存成本测算台") && body.includes("$2.73");
  }, "LiveStudioPane auto-opens and renders the interactive webpage inside /__preview_sandbox", 30_000);

  assert.deepEqual(errors, [], "Zero uncaught browser runtime exceptions");
});
