import assert from "node:assert/strict";
import { mkdir, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[PORT-DESK-PROJECT] a chat started from a workspace is bound at creation and the sidebar lists it under that workspace", async (t) => {
  // Bundles must sit inside the repo so they resolve the project's node_modules.
  const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
  await mkdir(cacheDir, { recursive: true });
  const dir = await mkdtemp(path.join(cacheDir, "project-workspace-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  // The project folder lives outside the checkout: a checkout under `.worktrees/` is Git
  // metadata the product refuses to bind (GRD-031).
  const projectParent = await mkdtemp(path.join(os.tmpdir(), "noexp-project-workspace-"));
  const project = path.join(projectParent, "northline");
  await mkdir(project);
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "app") });
  const realFetch = globalThis.fetch;
  const hadWindow = "window" in globalThis;
  t.after(async () => {
    globalThis.fetch = realFetch;
    if (!hadWindow) delete globalThis.window;
    await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(projectParent, { recursive: true, force: true });
  });

  // The product HTTP transport runs unchanged against the real server; Node fetch has no
  // cookie jar or page origin, so this shim supplies both.
  globalThis.window = {
    location: { href: `${server.baseUrl}/#token=${server.bootstrapToken}` },
    history: { replaceState() {} },
  };
  let cookie = "";
  globalThis.fetch = async (input, init = {}) => {
    const target = new URL(String(input), server.baseUrl);
    const headers = new Headers(init.headers);
    headers.set("origin", target.origin);
    if (cookie) headers.set("cookie", cookie);
    const response = await realFetch(target, { ...init, headers });
    const setCookie = response.headers.get("set-cookie");
    if (setCookie) cookie = setCookie.split(";", 1)[0];
    return response;
  };

  const ui = await bundleHarness(path.join(dir, "modules"), "project-workspace", [
    'export { ipc } from "@/core/transport";',
    'export { useConversationList } from "@/app/conversationList";',
    'export { I18nProvider, createTranslator } from "@/core/i18n";',
    'export { Sidebar } from "@/features/sidebar/Sidebar";',
  ], { liveZustand: true });
  const en = ui.createTranslator("en");
  const noop = () => {};
  const renderSidebar = (conversations) => renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.Sidebar, {
      open: true, isOverlay: false, searchQuery: "", conversations, activeConversationId: null,
      onCloseOverlay: noop, onSearchChange: noop, onSelectConversation: noop, onNewChat: noop,
      onNewChatInWorkspace: noop, onRenameConversation: noop, onExportConversation: noop, onDeleteConversation: noop,
    })));
  const list = () => ui.useConversationList.getState();

  const loose = await ui.ipc.createConversation({ title: "Loose notes" });
  assert.equal(loose.workspaceRoot, null);
  await list().refresh();
  const flat = renderSidebar(list().conversations);
  assert.ok(flat.includes("Loose notes"));
  assert.ok(!flat.includes(en("sidebar.noWorkspace")), "an all-unbound list has no workspace headers");

  const bound = await ui.ipc.createConversation({ title: "Fix narrow navigation", workspaceRoot: project });
  assert.equal(bound.workspaceRoot, await realpath(project), "bound in the creating call, no separate bind");

  await assert.rejects(
    ui.ipc.createConversation({ title: "Gone", workspaceRoot: path.join(projectParent, "missing") }),
    "a folder that cannot be bound is refused",
  );
  await list().refresh();
  assert.deepEqual(list().conversations.map((c) => c.title).sort(), ["Fix narrow navigation", "Loose notes"],
    "the refused creation left no conversation");

  const grouped = renderSidebar(list().conversations);
  const workspaceSection = grouped.match(/<section aria-label="northline"[\s\S]*?<\/section>/)?.[0];
  assert.ok(workspaceSection, "the workspace has its own group");
  assert.ok(workspaceSection.includes("Fix narrow navigation"));
  assert.ok(!workspaceSection.includes("Loose notes"));
  assert.ok(workspaceSection.includes(`aria-label="${en("sidebar.newChatInWorkspace", { name: "northline" })}"`));
  const looseSection = grouped.match(new RegExp(`<section aria-label="${en("sidebar.noWorkspace")}"[\\s\\S]*?</section>`))?.[0];
  assert.ok(looseSection?.includes("Loose notes"), "unbound chats keep their own group");
  assert.ok(grouped.indexOf("northline") < grouped.indexOf(en("sidebar.noWorkspace")), "the most recently created group comes first");
});
