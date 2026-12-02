import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[GOV-019] a skill saved through the skills store reaches the shared catalog and the tasks drawer without another fetch", async (t) => {
  // Bundles must sit inside the repo so they resolve the project's node_modules.
  const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
  await mkdir(cacheDir, { recursive: true });
  const dir = await mkdtemp(path.join(cacheDir, "skills-catalog-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "app") });
  const realFetch = globalThis.fetch;
  const hadWindow = "window" in globalThis;
  t.after(async () => {
    globalThis.fetch = realFetch;
    if (!hadWindow) delete globalThis.window;
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  });

  // The product HTTP transport runs unchanged: it reads the bootstrap token from the
  // page URL and talks to the real server. Node fetch has no cookie jar or page
  // origin, so this shim supplies both and records each command the frontend sends.
  globalThis.window = {
    location: { href: `${server.baseUrl}/#token=${server.bootstrapToken}` },
    history: { replaceState() {} },
  };
  let cookie = "";
  const commands = [];
  globalThis.fetch = async (input, init = {}) => {
    const target = new URL(String(input), server.baseUrl);
    const headers = new Headers(init.headers);
    headers.set("origin", target.origin);
    if (cookie) headers.set("cookie", cookie);
    if (target.pathname === "/api/command") commands.push(JSON.parse(init.body).cmd);
    const response = await realFetch(target, { ...init, headers });
    const setCookie = response.headers.get("set-cookie");
    if (setCookie) cookie = setCookie.split(";", 1)[0];
    return response;
  };

  const ui = await bundleHarness(path.join(dir, "modules"), "catalog", [
    'export { I18nProvider } from "@/core/i18n";',
    'export { ipc } from "@/core/transport";',
    'export { useSkillsCatalog } from "@/core/skillsCatalog";',
    'export { useSkillsStore } from "@/features/skills/store";',
    'export { createBlankSkillDraft } from "@/features/skills/skillLogic";',
    'export { useTasksStore } from "@/features/tasks/store";',
    'export { TasksDrawer } from "@/features/tasks/TasksDrawer";',
    'export { createBlankWorkTask } from "@/features/tasks/taskLogic";',
    'export { useSchedulesStore } from "@/features/schedules/store";',
  ], { liveZustand: true });

  // Start from an empty library so the checklist split action has exactly one possible source.
  for (const seeded of await ui.ipc.listSkills()) assert.equal(await ui.ipc.deleteSkill(seeded.id), true);
  await ui.ipc.saveWorkTask({ ...ui.createBlankWorkTask(null), title: "Ship the release" });
  await ui.useTasksStore.getState().refresh();
  await ui.useSchedulesStore.getState().refresh();
  assert.equal(ui.useTasksStore.getState().error, null);
  assert.equal(ui.useSchedulesStore.getState().error, null);
  ui.useTasksStore.getState().setActiveTab("work_tasks");
  const renderTasks = () => renderToStaticMarkup(React.createElement(ui.I18nProvider, { initialLocale: "en" },
    React.createElement(ui.TasksDrawer, { open: true, onClose() {}, embedded: true })));
  assert.match(renderTasks(), /Ship the release/);
  assert.doesNotMatch(renderTasks(), /Split from Skill/, "no checklist skill exists yet");

  const before = commands.length;
  const saved = await ui.useSkillsStore.getState().saveSkill({
    ...ui.createBlankSkillDraft(), id: "release-review", title: "Release review",
    systemPrompt: "Review the release.", checklist: ["Check notes", "Tag build"],
  });
  assert.equal(saved?.id, "release-review");
  const markup = renderTasks();
  assert.deepEqual(commands.slice(before), ["save_skill"], "consumers must not refetch the skills list");

  assert.match(markup, /Split from Skill/, "the tasks drawer offers the newly saved checklist skill");
  assert.deepEqual(ui.useSkillsCatalog.getState().skills.map((s) => s.id), ["release-review"]);

  const second = await ui.useSkillsStore.getState().saveSkill({
    ...ui.createBlankSkillDraft(), id: "triage", title: "Triage", systemPrompt: "Triage issues.",
  });
  assert.equal(second?.id, "triage");
  assert.deepEqual(ui.useSkillsCatalog.getState().skills.map((s) => s.id), ["triage", "release-review"]);
  const edited = await ui.useSkillsStore.getState().saveSkill({ ...saved, title: "Release review v2" });
  assert.equal(edited?.title, "Release review v2");
  assert.deepEqual(ui.useSkillsCatalog.getState().skills.map((s) => s.id), ["triage", "release-review"],
    "editing a skill keeps its place instead of moving it to the top");
  assert.equal(await ui.useSkillsStore.getState().deleteSkill("triage"), true);

  assert.equal(await ui.useSkillsStore.getState().deleteSkill("release-review"), true);
  assert.deepEqual(ui.useSkillsCatalog.getState().skills, []);
  assert.doesNotMatch(renderTasks(), /Split from Skill/, "a deleted skill disappears from tasks");
  assert.deepEqual(commands.slice(before), ["save_skill", "save_skill", "save_skill", "delete_skill", "delete_skill"]);
});
