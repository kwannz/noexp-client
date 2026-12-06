// CREAO-06: the composer's @ menu offers the tools of enabled local MCP plugins by the exact name the
// model calls them, and choosing one writes that name into the draft. Runs against a real `server`
// process (temporary data directory, real SQLite), the real Node MCP demo plugin under examples/ and the
// local Responses-protocol test gateway. The first test drives the real mention module in Node; the
// second drives the built app in an isolated headless Chromium with real key and mouse input.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

const OUT_DIR = path.resolve(".test-cache/creao-mcp-mentions");
const DEMO = path.resolve("examples/mcp-demo-plugin/server.mjs");
const PLUGIN_ID = "creao06-demo";
const SERVER_ID = "creao06_demo";
const ECHO = `mcp__${SERVER_ID}__echo_text`;
const SUM = `mcp__${SERVER_ID}__sum_numbers`;

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

async function startStack(t, dir, distDir) {
  const gateway = await createGateway();
  let server, client;
  deferCleanup(t, async () => {
    client?.close();
    await server?.stop();
    await gateway.close();
  });
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  return { gateway, server, client };
}

/** Registers the real demo plugin and walks it through both approval steps. */
async function enableDemoPlugin(client) {
  await client.command("register_plugin_manifest", { manifest: {
    id: PLUGIN_ID, name: "CREAO-06 Demo", version: "0.1.0", description: "Demo stdio plugin",
    command: "node", args: [DEMO], entryPath: DEMO, envAllowlist: ["PATH"], manifestHash: "", entryHash: "",
  } });
  await client.command("approve_plugin_start", { pluginId: PLUGIN_ID });
  return client.command("enable_plugin_tools", { pluginId: PLUGIN_ID });
}

test("[CREAO-06] only an enabled plugin's tools are offered, under the names the run gives the model", { timeout: 120_000 }, async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-mcp-mentions-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const { mcpMentionTools } = await bundleAndImport(OUT_DIR, "src/features/chat/mcpMentions.ts", "mcpMentions.mjs");
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>MCP mentions</title>");
  const { client } = await startStack(t, dir, dir);

  assert.deepEqual(mcpMentionTools(await client.command("list_plugins")), [], "no plugin, nothing to mention");
  await client.command("register_plugin_manifest", { manifest: {
    id: PLUGIN_ID, name: "CREAO-06 Demo", version: "0.1.0", description: "Demo stdio plugin",
    command: "node", args: [DEMO], entryPath: DEMO, envAllowlist: ["PATH"], manifestHash: "", entryHash: "",
  } });
  await client.command("approve_plugin_start", { pluginId: PLUGIN_ID });
  assert.deepEqual(mcpMentionTools(await client.command("list_plugins")), [], "tools waiting for the second approval are not offered");

  await client.command("enable_plugin_tools", { pluginId: PLUGIN_ID });
  const offered = mcpMentionTools(await client.command("list_plugins"));
  assert.deepEqual(offered.map((tool) => [tool.modelName, tool.toolName, tool.pluginName]), [
    [ECHO, "echo_text", "CREAO-06 Demo"],
    [SUM, "sum_numbers", "CREAO-06 Demo"],
  ]);
  assert.ok(offered.every((tool) => tool.description.length > 0), "each tool keeps the description from its plugin");

  await client.command("disable_plugin", { pluginId: PLUGIN_ID });
  assert.deepEqual(mcpMentionTools(await client.command("list_plugins")), [], "a disabled plugin's tools are not offered");
});

test("[CREAO-06] @ in the running app inserts an enabled MCP tool's name, the model gets that tool, and loading, failure and none are shown", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-mcp-mentions-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
  const { gateway, server, client } = await startStack(t, dir, distDir);
  await enableDemoPlugin(client);
  await client.command("create_conversation", { title: "MCP chat", activeModel: BENCH_MODEL });

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const draft = () => js(`document.querySelector('.workspace-composer textarea').value`);
  const options = () => js(`[...document.querySelectorAll('[data-testid="composer-mention-menu"] [role="option"]')].map((o) => o.querySelector('[data-label]').textContent)`);
  const status = () => js(`document.querySelector('[data-testid="composer-mention-status"]')?.textContent ?? null`);
  const typeText = async (text) => {
    await js(`document.querySelector('.workspace-composer textarea').focus()`);
    await page.call("Input.insertText", { text });
  };
  const clearDraft = async () => {
    await js(`(() => { const area = document.querySelector('.workspace-composer textarea'); area.focus(); area.setSelectionRange(0, area.value.length); })()`);
    for (const type of ["rawKeyDown", "keyUp"]) {
      await page.call("Input.dispatchKeyEvent", { type, key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    }
    await until(async () => (await draft()) === "", "The draft is cleared");
  };

  await selectHistoryItem(page, "MCP chat");
  await until(() => js(`document.querySelector("main")?.getAttribute("aria-label") === "MCP chat"`), "The chat opens");
  await until(() => js(`!!document.querySelector(".workspace-composer textarea")`), "The composer is ready");

  // While the plugin list is on its way the menu says so; then the real tools are offered by model name.
  await page.call("Network.enable");
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  let held = null;
  let failNext = false;
  const off = page.on("Fetch.requestPaused", ({ requestId, request }) => {
    const cmd = request.postData ? JSON.parse(request.postData).cmd : null;
    if (cmd === "list_plugins" && failNext) {
      failNext = false;
      page.call("Fetch.failRequest", { requestId, errorReason: "ConnectionRefused" });
      return;
    }
    if (cmd === "list_plugins" && !held) { held = requestId; return; }
    page.call("Fetch.continueRequest", { requestId });
  });
  await typeText("@echo");
  await until(() => held, "Opening the @ menu asks for the plugin list");
  await until(async () => (await status()) === "Loading MCP tools…", "The menu says the MCP tools are loading");
  await page.call("Fetch.continueRequest", { requestId: held });
  await until(async () => (await options()).includes(ECHO), "The enabled echo tool is offered by its model name");
  assert.ok(!(await options()).includes(SUM), "the query filters the MCP tools");
  assert.equal(await status(), null, "no status once the tools are listed");
  await pressKey(page, "ArrowDown", "ArrowDown");
  await pressKey(page, "ArrowUp", "ArrowUp");
  await until(async () => (await js(`document.querySelector('[data-testid="composer-mention-menu"] [aria-selected="true"] [data-label]')?.textContent`)) === ECHO,
    "The echo tool is highlighted");
  await pressKey(page, "Enter", "Enter");
  await until(async () => (await draft()) === `${ECHO} `, "Choosing writes the tool name in place of @echo");
  assert.equal(await js(`!!document.querySelector('[data-testid="composer-mention-menu"]')`), false, "the menu closes");

  // The model receives the same name among its tools, so the mention points at a real tool.
  const seen = Promise.withResolvers();
  gateway.on("creao06-ui", (rec) => {
    seen.resolve({ text: rec.lastUserText, tools: rec.toolNames });
    return { chunks: ["Noted."] };
  });
  await typeText("[[@creao06-ui]] repeat hello");
  await pressKey(page, "Enter", "Enter");
  const turn = await seen.promise;
  assert.ok(turn.text.startsWith(`${ECHO} [[@creao06-ui]]`), turn.text);
  assert.ok(turn.tools.includes(ECHO), turn.tools.join());

  // A failed plugin list is shown with its reason and Retry asks the real server again.
  await until(async () => (await draft()) === "", "Sending clears the draft");
  failNext = true;
  await typeText("@sum");
  await until(async () => (await status())?.startsWith("Could not load MCP tools"), "The failure is shown in the menu");
  await clickButton(page, '[data-testid="composer-mention-status"]', "Retry");
  await until(async () => (await options()).includes(SUM), "Retry lists the tools from the server");
  assert.equal(await draft(), "@sum", "retrying leaves the draft as typed");
  await pressKey(page, "Escape", "Escape");
  await clearDraft();
  off();
  await page.call("Fetch.disable");

  // With the plugin disabled the menu says no MCP tool is enabled, and the other mentions stay.
  await client.command("disable_plugin", { pluginId: PLUGIN_ID });
  await typeText("@");
  await until(async () => (await status()) === "No MCP tools are enabled. Enable them in MCP Plugins.", "The menu says no MCP tool is enabled");
  assert.ok(!(await options()).some((label) => label.startsWith("mcp__")), "no MCP tool is offered");
  assert.ok(!(await options()).includes("ego lite"), "the duplicate @ego lite item is removed");
  assert.ok((await options()).includes("Researcher"), "the other @ items are still offered");
  // Leaving the draft closes the menu; it does not stay open over other surfaces.
  await js(`document.querySelector('.workspace-composer textarea').blur()`);
  await until(async () => !(await js(`!!document.querySelector('[data-testid="composer-mention-menu"]')`)), "Leaving the draft closes the menu");
  await js(`(() => { const area = document.querySelector('.workspace-composer textarea'); area.focus(); area.setSelectionRange(1, 1); area.click(); })()`);
  await until(async () => (await options()).includes("Researcher"), "Coming back to the @ opens the menu again");
  // Once the list has loaded, an @ that matches nothing shows no menu and references no listbox.
  await page.call("Input.insertText", { text: "zzz-nothing" });
  await until(async () => !(await js(`!!document.querySelector('[data-testid="composer-mention-menu"]')`)), "An @ with no match shows no menu");
  assert.equal(await js(`document.querySelector('.workspace-composer textarea').getAttribute('aria-controls')`), null);
  assert.deepEqual(errors, []);
});
