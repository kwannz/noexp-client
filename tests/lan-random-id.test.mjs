import assert from "node:assert/strict";
import http from "node:http";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { networkInterfaces, tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { chromiumExecutable, startTestChromium, until } from "./helpers/chromium.mjs";

test("[NC-CL-09-LAN-01] group controls mount and generate real random IDs on ordinary LAN HTTP", { timeout: 30_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const host = Object.values(networkInterfaces()).flat().find(info => info && !info.internal && info.family === "IPv4" && /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(info.address))?.address;
  if (!host) return t.skip("Requires a private IPv4 interface for a real non-loopback HTTP origin");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-lan-id-"));
  await mkdir(".test-cache", { recursive: true });
  const entryDir = await mkdtemp(path.resolve(".test-cache/lan-id-"));
  const entry = path.join(entryDir, "entry.tsx");
  await writeFile(entry, [
    'import React from "react";',
    'import { createRoot } from "react-dom/client";',
    'import { I18nProvider } from "@/core/i18n";',
    'import { GroupMembersBar } from "@/features/chat/GroupMembersBar";',
    'import { generateTerminalExecId } from "@/features/terminal/store";',
    'import { createWorkflowStep } from "@/features/workflows/store";',
    'window.makeIds = () => Array.from({ length: 128 }, () => ({ terminal: generateTerminalExecId(), step: createWorkflowStep("LAN workflow step").id }));',
    'createRoot(document.getElementById("root")).render(<I18nProvider initialLocale="en"><GroupMembersBar conversationId={null} models={[]} /><p data-testid="mounted">Mounted</p></I18nProvider>);',
  ].join("\n"));
  const bundle = await build({ configFile: false, logLevel: "silent", resolve: { alias: { "@": path.resolve("src") } }, define: { "process.env.NODE_ENV": JSON.stringify("production") }, build: { write: false, lib: { entry, formats: ["iife"], name: "LanIds", fileName: () => "app.js" } } });
  const script = (Array.isArray(bundle) ? bundle : [bundle]).flatMap(result => result.output).find(output => output.type === "chunk")?.code;
  assert.ok(script, "Vite must build the actual UI and stores before starting the browser");
  const server = http.createServer((req, res) => {
    if (req.url === "/app.js") { res.writeHead(200, { "content-type": "text/javascript" }); res.end(script); }
    else { res.writeHead(200, { "content-type": "text/html" }); res.end('<!doctype html><div id="root"></div><script src="/app.js"></script>'); }
  });
  let browser;
  await new Promise(resolve => server.listen(0, host, resolve));
  try {
    browser = await startTestChromium(binary, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.navigate", { url: `http://${host}:${server.address().port}/` });
    await until(() => page.evaluate(`location.hostname === ${JSON.stringify(host)} && document.readyState === 'complete'`), "LAN page should finish loading");
    assert.deepEqual(await page.evaluate("({ secure: isSecureContext, uuid: typeof crypto.randomUUID, random: typeof crypto.getRandomValues })"), { secure: false, uuid: "undefined", random: "function" });
    assert.deepEqual(errors, [], "the real GroupMembersBar must not crash while rendering on LAN HTTP");
    await until(() => page.evaluate("!!document.querySelector('[data-testid=mounted]')"), "the group controls must leave the surrounding app mounted");
    const ids = await page.evaluate("window.makeIds()");
    assert.equal(new Set(ids.map(({ terminal }) => terminal)).size, ids.length);
    assert.equal(new Set(ids.map(({ step }) => step)).size, ids.length);
    assert.ok(ids.every(({ terminal }) => /^term-[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/.test(terminal)));
    assert.ok(ids.every(({ step }) => /^step-[\da-f]{8}$/.test(step)));
  } finally {
    const stopped = await Promise.allSettled([browser?.stop()]);
    await new Promise(resolve => { server.closeAllConnections(); server.close(resolve); });
    const removed = await Promise.allSettled([rm(dir, { recursive: true, force: true }), rm(entryDir, { recursive: true, force: true })]);
    const errors = [...stopped, ...removed].filter(result => result.status === "rejected").map(result => result.reason);
    if (errors.length) throw new AggregateError(errors, "The LAN browser test could not clean up");
  }
});
