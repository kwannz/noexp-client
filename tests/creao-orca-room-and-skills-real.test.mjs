/**
 * 职责：真实浏览器端到端验收 CREAO 1:1 外框（底部不裁切）、双栏技能库模板安装与确认删除，以及 Orca 风格群聊房间创建、点击 `@` 提及、成员暂停与删除闭环。
 * 边界与依赖：归属 `tests/`，启动真实 `server` + SQLite + 环回网关 + 隔离 Chromium，零 Mock 后端。
 * 核心不变量/约束：创建群聊后侧栏「房间」显示成员计数；技能安装后支持确认弹窗删除；零未捕获前端异常。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("[CREAO-ORCA-E2E] sidebar rooms, Orca group create/mention/delete, and 2-col Skills template install & delete work end-to-end", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("No isolated Chromium available");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-creao-orca-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const gateway = await createGateway();
  let server, client, browser;
  deferCleanup(t, async () => { await browser?.stop(); client?.close(); await server?.stop(); await gateway.close(); });
  server = await startServer({
    binary: serverBinary().path,
    distDir: await ensureTestDistDir(path.join(dir, "dist")),
    dataDir: path.join(dir, "data"),
    gatewayPort: gateway.port,
  });
  client = await connect(server, gateway.baseUrl);
  await client.command("create_conversation", { title: "Direct thread", activeModel: BENCH_MODEL });

  browser = await startTestChromium(executable, path.join(dir, "chromium"), ["--window-size=1440,900"]);
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","zh-CN")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expr) => page.evaluate(expr);

  // 1. Sidebar footer is visible and not clipped below viewport.
  await selectHistoryItem(page, "Direct thread");
  await until(() => js('!!document.querySelector("[data-testid=sidebar-create-group]")'), "sidebar Rooms create button renders");
  const footerInView = await js('(() => { const f = document.querySelector("aside [data-tool-entry=settings]"); if (!f) return false; const r = f.getBoundingClientRect(); return r.bottom <= innerHeight && r.height > 0; })()');
  assert.equal(footerInView, true, "sidebar footer stays visible inside viewport without clipping");

  // 2. Create an Orca-style group room via Sidebar "+ 创建群聊".
  await until(() => js('document.querySelector("[data-testid=topnav-model-name]")?.textContent?.trim().length > 0'), "models synced");
  await clickElement(page, "[data-testid=sidebar-create-group]");
  await until(() => js('!!document.querySelector("[data-testid=group-room-modal]")'), "create group modal opens");
  await js(`(() => {
    const modal = document.querySelector("[data-testid=group-room-modal]");
    const nameInput = modal.querySelector('input[type="text"]');
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    setter.call(nameInput, "ai.noexp.net营销增长");
    nameInput.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await until(() => js('document.querySelector("[data-testid=group-room-modal] input[type=text]")?.value === "ai.noexp.net营销增长"'), "room title typed");
  await clickElement(page, "[data-testid=group-room-submit]");
  await until(() => js('!!document.querySelector("[data-testid=group-members-bar]")'), "group room opens with Orca header bar");
  assert.equal(await js('document.querySelectorAll("[data-testid=group-members-bar]").length'), 1, "exactly one GroupMembersBar renders without duplicate sibling-key zombies");
  await until(() => js('document.querySelector("aside")?.textContent.includes("ai.noexp.net营销增长") && document.querySelector("aside")?.textContent.includes("2 位成员")'),
    "new group room appears in Sidebar Rooms section with 2 members");

  // 3. Click member chip to insert @Leo into composer.
  await clickElement(page, '[data-testid="group-members-bar"] [data-testid^="group-member-"]');
  await until(() => js('document.querySelector(".workspace-composer textarea")?.value.includes("@Leo")'),
    "clicking member avatar chip inserts @Leo mention into composer");

  // 4. Delete group room from GroupMembersBar.
  await clickElement(page, "[data-testid=group-delete-trigger]");
  await clickElement(page, "[data-testid=group-delete-confirm]");
  await until(() => js('!document.querySelector(\'[data-testid^="sidebar-room-"]\')'),
    "deleted group room disappears from Sidebar Rooms");

  // 5. Open CREAO 2-column Skills Library, install starter template, then delete it via confirm modal.
  await clickElement(page, 'aside [data-tool-entry="skills"]');
  await until(() => js('location.pathname === "/skills" && document.querySelector("[data-testid=entity-view]")?.textContent.includes("选择一个技能")'),
    "2-column Skills Library renders CREAO empty detail prompt");
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.includes("Code Review & Risk Audit"));
    btn?.click();
  })()`);
  await until(() => js('document.querySelector("[data-testid=entity-view]")?.textContent.includes("保存到我的技能")'),
    "selecting a starter template shows detail preview and install button");
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.includes("保存到我的技能"));
    btn?.click();
  })()`);
  await until(() => js('document.querySelector("[data-testid=entity-view]")?.textContent.includes("我的技能 (1)")'),
    "installed template persists into My skills (1)");
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.trim() === "删除");
    btn?.click();
  })()`);
  await until(() => js('[...document.querySelectorAll("[role=dialog][aria-modal=true]")].some((d) => !d.inert && d.checkVisibility())'), "delete confirmation modal opens for skill");
  await js(`(() => {
    const dlg = [...document.querySelectorAll('[role="dialog"][aria-modal="true"]')].find((d) => !d.inert && d.checkVisibility());
    const btn = [...(dlg?.querySelectorAll("button") ?? [])].find((b) => b.textContent?.trim() === "删除");
    btn?.click();
  })()`);
  await until(() => js('document.querySelector("[data-testid=entity-view]")?.textContent.includes("我的技能 (0)")'),
    "confirming delete removes skill back to My skills (0)");

  assert.deepEqual(errors, [], "zero uncaught runtime errors");
});
