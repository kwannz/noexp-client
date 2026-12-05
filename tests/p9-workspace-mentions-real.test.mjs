/**
 * 职责：在真实服务、Git 工作区、pi 和隔离 Chromium 中验证文件提及及动态规则。
 * 边界与依赖：仅替代外部模型网关，实际应用和文件读取路径保持原样。
 * 核心不变量：匹配指令随读文件后的下一次请求更新；选择、取消、失败与空状态均可观察。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

async function setup(t, dist) {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-p9-mentions-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const gateway = await createGateway();
  gateway.state.captureText = true;
  let server, client;
  deferCleanup(t, async () => { client?.close(); await server?.stop(); await gateway.close(); });
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>mentions</title>");
  server = await startServer({ binary: serverBinary().path, distDir: dist ? await ensureTestDistDir(path.join(dir, "dist")) : dir, dataDir: path.join(dir, "data"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  const root = makeWorkspace(dir, "repo", {
    "AGENTS.md": "ROOT_RULE",
    "src/AGENTS.md": "NESTED_RULE",
    "src/important.rs": "fn important() {}\n",
    ".noexp/rules/rust.md": '---\nglobs: ["src/**/*.rs"]\n---\nINITIAL_RUST_RULE',
    ".noexp/rules/web.md": '---\nglobs: ["**/*.tsx"]\n---\nWEB_ONLY_RULE',
    ".env": "PROTECTED_MARKER=secret",
  });
  const chat = await client.command("create_conversation", { title: "Workspace mentions", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: root });
  return { dir, gateway, server, client, root, chat };
}

test("[P9-MENTIONS] real pi read dynamically loads ancestor and matching glob rules", { timeout: 120_000 }, async (t) => {
  const { gateway, client, root, chat } = await setup(t, false);
  let second = null;
  gateway.on("p9-dynamic", async (rec, seq) => {
    if (seq === 0) {
      await writeFile(path.join(root, ".noexp/rules/rust.md"), '---\nglobs: ["src/**/*.rs"]\n---\nUPDATED_RUST_RULE');
      return { toolCalls: [{ id: "p9_read_file", name: "read", arguments: JSON.stringify({ path: "src/important.rs" }) }] };
    }
    second = rec.allText;
    return { chunks: ["Read with matching instructions."] };
  });
  const sent = await client.command("send_message", { req: { conversationId: chat.id, parentId: null, content: "[[@p9-dynamic]] Read src/important.rs.", model: null, skillId: null, attachments: [], enableThinking: false, enableBrowser: false } });
  assert.ok(await client.waitTerminal(sent.runId, 60_000));
  assert.ok(second, JSON.stringify(client.events));
  for (const value of ["NESTED_RULE", "UPDATED_RUST_RULE", "fn important()"] ) assert.ok(second.includes(value), `${value}: ${second}`);
  assert.ok(!second.includes("WEB_ONLY_RULE"), second);
});

test("[P9-MENTIONS] running composer attaches fuzzy selection and exposes empty/error/cancel states", { timeout: 180_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("No isolated Chromium available");
  const { dir, server, client, root, chat } = await setup(t, true);
  const empty = await client.command("create_conversation", { title: "Unbound mentions", activeModel: BENCH_MODEL });
  assert.deepEqual((await client.command("list_workspace_mentions", { conversationId: empty.id })).targets, []);
  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());
  const page = await browser.open("about:blank");
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  await selectHistoryItem(page, "Workspace mentions");
  const js = (source) => page.evaluate(source);
  const type = async (text) => { await js('document.querySelector(".workspace-composer textarea").focus()'); await page.call("Input.insertText", { text }); };
  const select = async () => { await type("@file:simrs"); await until(() => js('!!document.querySelector(\'[data-testid="composer-mention-menu"] [data-label]\')?.textContent.includes("src/important.rs")'), "fuzzy file candidate"); await pressKey(page, "Enter", "Enter"); };
  await until(() => js('!!document.querySelector(".workspace-composer textarea")'), "composer");
  await select();
  await until(() => js('!!document.querySelector(\'button[aria-label="Remove attachment"]\')'), "file attached");
  await clickElement(page, 'button[aria-label="Remove attachment"]');

  let held = null;
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  const off = page.on("Fetch.requestPaused", ({ requestId, request }) => {
    if (request.postData && JSON.parse(request.postData).cmd === "read_workspace_mention") held = requestId;
    else void page.call("Fetch.continueRequest", { requestId });
  });
  await select();
  await until(() => held, "context request held before actual read");
  await clickElement(page, '.workspace-composer [role="status"] button');
  await page.call("Fetch.continueRequest", { requestId: held });
  await page.call("Fetch.disable"); off();
  await until(() => js('!document.querySelector(\'.workspace-composer [role="status"] button\')'), "attachment cancelled");
  assert.equal(await js('!!document.querySelector(\'button[aria-label="Remove attachment"]\')'), false);

  // The live index sees this file, then its actual contents become too large before selection.
  await writeFile(path.join(root, "src/important.rs"), "x".repeat(33 * 1024));
  await select();
  await until(() => js('document.querySelector(".workspace-composer [role=alert]")?.textContent.includes("32 KiB")'), "oversized context is refused visibly");
  assert.equal(await js('!!document.querySelector(\'button[aria-label="Remove attachment"]\')'), false);
});
