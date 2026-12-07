/**
 * 职责：端到端验收系统技能纯函数触发解析、真实 server HTTP IPC 与持久化，以及真实 Chromium `/skills` 与输入框 `/`、`@` 交互闭环。
 * 边界与依赖：归属 `tests/`，复用真实 `crates/server`、SQLite、环回网关与隔离 Chromium，零源码文本扫描。
 * 核心不变量/约束：新库 `list_skills` 保持空且 `/skills` 默认选中首个模板；系统技能按需加载与开关持久化跨刷新一致；零未捕获前端异常。
 */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import fc from "fast-check";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-system-skills");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[SYSTEM-SKILLS-01] slash trigger, system skill query matching, priority partition, frontmatter fork, and @mention extraction satisfy core invariants", async () => {
  const [helpers, mentions, detailMod] = await Promise.all([
    bundleAndImport(outDir, "src/core/skillHelpers.ts", "skillHelpers.mjs"),
    bundleAndImport(outDir, "src/core/atMentions.ts", "atMentions.mjs"),
    bundleAndImport(outDir, "src/features/skills/SystemSkillDetail.tsx", "systemSkillDetail.mjs"),
  ]);

  assert.deepEqual(helpers.findComposerTrigger("/skill:arch", 11), {
    marker: "/",
    query: "skill:arch",
    start: 0,
    end: 11,
  });
  assert.deepEqual(helpers.findComposerTrigger("line 1\n  /skill:poteto-mode", 27), {
    marker: "/",
    query: "skill:poteto-mode",
    start: 9,
    end: 27,
  });
  assert.equal(helpers.findComposerTrigger("/tmp/a"), null, "filesystem paths must not open slash trigger");
  assert.equal(helpers.findComposerTrigger("https://example.com/skill:arch"), null, "URLs must not open slash trigger");
  assert.equal(helpers.findComposerTrigger("prefix /skill:arch"), null, "mid-line slashes must not open slash trigger");

  const skillIdArb = fc.stringMatching(/^[a-z][a-z0-9-]{1,18}$/);
  fc.assert(
    fc.property(skillIdArb, fc.stringMatching(/^[ \t]{0,4}$/), (id, indent) => {
      const draft = `${indent}/skill:${id}`;
      const trigger = helpers.findComposerTrigger(draft, draft.length);
      assert.deepEqual(trigger, {
        marker: "/",
        query: `skill:${id}`,
        start: indent.length,
        end: draft.length,
      });
    }),
  );

  fc.assert(
    fc.property(skillIdArb, skillIdArb, (seg1, seg2) => {
      assert.equal(helpers.findComposerTrigger(`/${seg1}/${seg2}`), null);
      assert.equal(helpers.findComposerTrigger(`see https://${seg1}.dev/${seg2}`), null);
    }),
  );

  const architect = {
    id: "architect",
    packId: "pstack",
    name: "architect",
    description: "Sketch types, signatures, and module structure before code.",
    kind: "task",
    category: "development",
    slashCommand: "/skill:architect",
    disableModelInvocation: true,
    enabled: true,
    referenceCount: 0,
  };
  for (const query of ["architect", "arch", "skill:arch", "/skill:arch", "signatures", "development", "task", "/skill:architect"]) {
    assert.equal(helpers.matchesSystemSkillQuery(architect, query), true, `query '${query}' should match architect`);
  }
  assert.equal(helpers.matchesSystemSkillQuery(architect, "nonexistent-skill-xyz"), false);

  fc.assert(
    fc.property(fc.string({ maxLength: 24 }), (raw) => {
      const clean = raw.trim();
      if (/^\/?skill:/i.test(clean)) return;
      assert.equal(
        helpers.matchesSystemSkillQuery(architect, `skill:${clean}`),
        helpers.matchesSystemSkillQuery(architect, clean),
      );
    }),
  );

  const combined = [
    { id: "custom-review", title: "Custom Review" },
    { id: "architect", title: "architect", explicitOnly: true },
    { id: "how", title: "how", explicitOnly: true },
    { id: "bro", title: "bro", explicitOnly: true },
    { id: "why", title: "why", explicitOnly: true },
    { id: "teach", title: "teach", explicitOnly: true },
    { id: "tdd", title: "tdd" },
  ];
  assert.deepEqual(
    mentions.parseAtMentions("hey @bro explain @how and @why to @teach", combined).preloadSkills,
    [],
    "bare @how/@bro/@why/@teach prose must never trigger explicitOnly system skills",
  );
  const parsed = mentions.parseAtMentions("please @custom-review and @skill:architect and @tdd", combined);
  assert.deepEqual(parsed.preloadSkills, ["custom-review", "architect", "tdd"]);
  assert.deepEqual(parsed.directDelegations, []);

  fc.assert(
    fc.property(skillIdArb, (id) => {
      const bareUser = mentions.parseAtMentions(`run @skill:${id} then @${id}`, [{ id, title: id }]);
      assert.deepEqual(bareUser.preloadSkills, [id]);
      const bareSystem = mentions.parseAtMentions(`prose mentioning @${id}`, [{ id, title: id, explicitOnly: true }]);
      assert.deepEqual(bareSystem.preloadSkills, []);
      const explicitSystem = mentions.parseAtMentions(`invoke @skill:${id}`, [{ id, title: id, explicitOnly: true }]);
      assert.deepEqual(explicitSystem.preloadSkills, [id]);
    }),
  );

  // forkSystemSkillDraft: strips leading YAML frontmatter cleanly and tags with [skill.packId, skill.kind]
  const customPackSkill = { ...architect, packId: "acme-pack", kind: "task" };
  const forkedLf = detailMod.forkSystemSkillDraft(customPackSkill, {
    id: "architect",
    slashCommand: "/skill:architect",
    markdown: "---\nname: architect\ndescription: Sketch structure\n---\n\n# Architect\n\n---\nKeep horizontal rule.",
    relativeFiles: [],
  });
  assert.equal(forkedLf.id, "architect");
  assert.deepEqual(forkedLf.tags, ["acme-pack", "task"]);
  assert.equal(forkedLf.systemPrompt, "# Architect\n\n---\nKeep horizontal rule.");
  assert.equal(forkedLf.systemPrompt.startsWith("---"), false);

  const forkedCrlf = detailMod.forkSystemSkillDraft(customPackSkill, {
    id: "architect",
    slashCommand: "/skill:architect",
    markdown: "---\r\nname: architect\r\n---\r\n\r\n# CRLF Body",
    relativeFiles: [],
  });
  assert.equal(forkedCrlf.systemPrompt, "# CRLF Body");

  const yamlKeyArb = fc.stringMatching(/^[a-z]{1,10}$/);
  const yamlValArb = fc.stringMatching(/^[a-zA-Z0-9 _.-]{1,20}$/);
  const bodyArb = fc.stringMatching(/^[#a-zA-Z0-9][a-zA-Z0-9 \n_-]{0,40}$/);
  fc.assert(
    fc.property(yamlKeyArb, yamlValArb, bodyArb, fc.constantFrom("\n", "\r\n"), (key, val, body, eol) => {
      const md = `---${eol}${key}: ${val}${eol}---${eol}${eol}${body}`;
      const draft = detailMod.forkSystemSkillDraft(customPackSkill, {
        id: customPackSkill.id,
        slashCommand: customPackSkill.slashCommand,
        markdown: md,
        relativeFiles: [],
      });
      assert.equal(draft.systemPrompt, body);
      assert.deepEqual(draft.tags, [customPackSkill.packId, customPackSkill.kind]);
    }),
  );

  // Managed > Portable > System priority partition + @skill: prefix stripping
  const mkSys = (id, kind = "task") => ({
    ...architect,
    id,
    name: id,
    kind,
    slashCommand: `/skill:${id}`,
  });
  const partitioned = helpers.partitionSkillsByPriority(
    [{ id: "my_custom" }],
    [
      { name: "my-custom", scope: "user" },
      { name: "architect", scope: "project" },
      { name: "ignored-managed", scope: "managed" },
    ],
    [mkSys("my-custom"), mkSys("architect"), mkSys("tdd")],
  );
  assert.deepEqual(partitioned.portableSkills.map((s) => s.name), ["architect"], "portable survives system shadow but yields to managed");
  assert.deepEqual(partitioned.availableSystemSkills.map((s) => s.id), ["tdd"], "system yields to both managed and portable");
  assert.equal(helpers.stripSkillQueryPrefix("skill:arch"), "arch");
  assert.equal(helpers.stripSkillQueryPrefix("/skill:Arch"), "arch");

  fc.assert(
    fc.property(
      fc.array(skillIdArb, { maxLength: 8 }),
      fc.array(skillIdArb, { maxLength: 8 }),
      fc.array(skillIdArb, { maxLength: 8 }),
      (managedIds, portableIds, systemIds) => {
        const res = helpers.partitionSkillsByPriority(
          managedIds.map((id) => ({ id })),
          portableIds.map((name) => ({ name, scope: "project" })),
          systemIds.map((id) => mkSys(id)),
        );
        const portSet = new Set(res.portableSkills.map((d) => helpers.sanitizeSkillSlug(d.name)));
        const sysSet = new Set(res.availableSystemSkills.map((s) => helpers.sanitizeSkillSlug(s.id)));
        for (const slug of portSet) assert.equal(res.managedSlugs.has(slug), false);
        for (const slug of sysSet) {
          assert.equal(res.managedSlugs.has(slug), false);
          assert.equal(portSet.has(slug), false);
        }
        for (const p of portableIds) {
          const slug = helpers.sanitizeSkillSlug(p);
          if (!res.managedSlugs.has(slug)) assert.equal(portSet.has(slug), true);
        }
      },
    ),
  );
});

test("[SYSTEM-SKILLS-01] real server HTTP IPC and Zustand catalog store load, toggle, and persist system skills", { timeout: 120_000 }, async (t) => {
  const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
  await mkdir(cacheDir, { recursive: true });
  const dir = await mkdtemp(path.join(cacheDir, "system-skills-ipc-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>System Skills IPC</title>");
  const gateway = await createGateway();
  const server = await startServer({
    binary: serverBinary().path,
    distDir,
    dataDir: path.join(dir, "app"),
    gatewayPort: gateway.port,
  });
  const realFetch = globalThis.fetch;
  const hadWindow = "window" in globalThis;
  t.after(async () => {
    globalThis.fetch = realFetch;
    if (!hadWindow) delete globalThis.window;
    await server.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
  });

  const client = await connect(server, gateway.baseUrl);
  t.after(() => client.close());

  assert.deepEqual(await client.command("list_skills"), [], "SEED-SKILLS-DEL-01: fresh DB has 0 user skills");
  const initialCatalog = await client.command("list_system_skills");
  assert.equal(initialCatalog.status.kind, "ready");
  assert.equal(initialCatalog.packId, "pstack");
  assert.equal(initialCatalog.skills.length, 60);
  assert.equal(initialCatalog.preferences.packEnabled, true);
  assert.equal(initialCatalog.preferences.autoRouteMandate, true);

  const poteto = await client.command("get_system_skill_content", { skillId: "poteto-mode" });
  assert.equal(poteto.id, "poteto-mode");
  assert.equal(poteto.slashCommand, "/skill:poteto-mode");
  assert.match(poteto.markdown, /# Poteto mode/);
  assert.ok(poteto.relativeFiles.some((f) => f.includes("playbooks/")), "poteto-mode includes bundled playbooks");

  const toggledMandate = await client.command("update_system_skill_state", {
    op: { op: "set_auto_route_mandate", enabled: false },
  });
  assert.equal(toggledMandate.preferences.autoRouteMandate, false);
  const toggledArchitect = await client.command("update_system_skill_state", {
    op: { op: "set_skill_enabled", id: "architect", enabled: false },
  });
  assert.equal(toggledArchitect.skills.find((s) => s.id === "architect")?.enabled, false);

  const reread = await client.command("list_system_skills");
  assert.equal(reread.preferences.autoRouteMandate, false);
  assert.ok(reread.preferences.disabledIds.includes("architect"));

  const reset = await client.command("update_system_skill_state", { op: { op: "reset_defaults" } });
  assert.equal(reset.preferences.packEnabled, true);
  assert.equal(reset.preferences.autoRouteMandate, true);
  assert.deepEqual(reset.preferences.disabledIds, []);

  globalThis.window = {
    location: { href: `${server.baseUrl}/` },
    history: { replaceState() {} },
  };
  let cookie = "";
  const commands = [];
  let fetchHook = null;
  globalThis.fetch = async (input, init = {}) => {
    const target = new URL(String(input), server.baseUrl);
    const headers = new Headers(init.headers);
    headers.set("origin", target.origin);
    if (cookie) headers.set("cookie", cookie);
    const body = target.pathname === "/api/command" ? JSON.parse(init.body) : null;
    if (body) commands.push(body.cmd);
    const send = async () => {
      const response = await realFetch(target, { ...init, headers });
      const setCookie = response.headers.get("set-cookie");
      if (setCookie) cookie = setCookie.split(";", 1)[0];
      return response;
    };
    return fetchHook ? fetchHook(body, send) : send();
  };

  const ui = await bundleHarness(path.join(dir, "modules"), "sys-catalog", [
    'export { useSystemSkillsCatalog, selectEnabledSystemSkills } from "@/core/systemSkillsCatalog";',
  ], { liveZustand: true });

  assert.equal("loaded" in ui.useSystemSkillsCatalog.getState(), false, "shadow loaded boolean must be removed");

  const [first, second] = await Promise.all([
    ui.useSystemSkillsCatalog.getState().ensureLoaded(),
    ui.useSystemSkillsCatalog.getState().ensureLoaded(),
  ]);
  assert.equal(first?.skills.length, 60);
  assert.equal(second?.skills.length, 60);
  assert.deepEqual(commands, ["list_system_skills"], "concurrent ensureLoaded coalesces into a single IPC call");

  const updated = await ui.useSystemSkillsCatalog.getState().applyPrefOp({
    op: "set_auto_route_mandate",
    enabled: false,
  });
  assert.equal(updated?.preferences.autoRouteMandate, false);
  assert.equal(ui.useSystemSkillsCatalog.getState().catalog?.preferences.autoRouteMandate, false);
  assert.deepEqual(commands, ["list_system_skills", "update_system_skill_state"], "applyPrefOp updates catalog in place without refetch");

  const loadedContent = await ui.useSystemSkillsCatalog.getState().loadContent("poteto-mode");
  let notifications = 0;
  const unsub = ui.useSystemSkillsCatalog.subscribe(() => { notifications += 1; });
  const cachedContent = await ui.useSystemSkillsCatalog.getState().loadContent("poteto-mode");
  unsub();
  assert.equal(notifications, 0, "cache hit with clean state must not trigger redundant Zustand notifications");
  assert.equal(loadedContent?.id, "poteto-mode");
  assert.equal(cachedContent?.markdown, loadedContent?.markdown);
  assert.deepEqual(
    commands,
    ["list_system_skills", "update_system_skill_state", "get_system_skill_content"],
    "second loadContent hits cache without extra IPC",
  );

  // Concurrent refresh + applyPrefOp (both orderings) must never leave loading/saving stuck true.
  const deferred = () => {
    let resolve;
    const promise = new Promise((r) => { resolve = r; });
    return { promise, resolve };
  };

  // Race A: refresh starts first (slow), applyPrefOp overtakes it and finishes first.
  const gateRefresh = deferred();
  const refreshEntered = deferred();
  fetchHook = async (body, send) => {
    if (body?.cmd === "list_system_skills") {
      refreshEntered.resolve();
      const res = await send();
      await gateRefresh.promise;
      return res;
    }
    return send();
  };
  const slowRefresh = ui.useSystemSkillsCatalog.getState().refresh();
  await refreshEntered.promise;
  const fastSave = ui.useSystemSkillsCatalog.getState().applyPrefOp({ op: "set_auto_route_mandate", enabled: true });
  await fastSave;
  assert.equal(ui.useSystemSkillsCatalog.getState().saving, false, "saving clears after fast applyPrefOp");
  assert.equal(ui.useSystemSkillsCatalog.getState().loading, true, "loading stays true while slow refresh is in flight");
  gateRefresh.resolve();
  await slowRefresh;
  assert.equal(ui.useSystemSkillsCatalog.getState().loading, false, "stale refresh still clears loading in finally");
  assert.equal(ui.useSystemSkillsCatalog.getState().saving, false, "saving stays false");
  assert.equal(ui.useSystemSkillsCatalog.getState().catalog?.preferences.autoRouteMandate, true, "stale refresh does not overwrite newer save");

  // Race B: applyPrefOp starts first (slow), refresh overtakes it and finishes first.
  const gateSave = deferred();
  const saveEntered = deferred();
  fetchHook = async (body, send) => {
    if (body?.cmd === "update_system_skill_state") {
      saveEntered.resolve();
      const res = await send();
      await gateSave.promise;
      return res;
    }
    return send();
  };
  const slowSave = ui.useSystemSkillsCatalog.getState().applyPrefOp({ op: "set_auto_route_mandate", enabled: false });
  await saveEntered.promise;
  const fastRefresh = ui.useSystemSkillsCatalog.getState().refresh();
  await fastRefresh;
  assert.equal(ui.useSystemSkillsCatalog.getState().loading, false, "loading clears after fast refresh");
  assert.equal(ui.useSystemSkillsCatalog.getState().saving, true, "saving stays true while slow applyPrefOp is in flight");
  gateSave.resolve();
  await slowSave;
  assert.equal(ui.useSystemSkillsCatalog.getState().saving, false, "stale applyPrefOp still clears saving in finally");
  assert.equal(ui.useSystemSkillsCatalog.getState().loading, false, "loading stays false");

  // Version bump and non-ready status in refresh() invalidate cached contentById.
  fetchHook = async (body, send) => {
    const res = await send();
    if (body?.cmd === "list_system_skills") {
      const payload = await res.json();
      payload.version = "9.9.9-bump";
      return new Response(JSON.stringify(payload), { status: res.status, headers: res.headers });
    }
    return res;
  };
  assert.ok(ui.useSystemSkillsCatalog.getState().contentById["poteto-mode"], "poteto-mode cached before bump");
  await ui.useSystemSkillsCatalog.getState().refresh();
  assert.deepEqual(ui.useSystemSkillsCatalog.getState().contentById, {}, "version change clears stale contentById");

  fetchHook = null;
  await ui.useSystemSkillsCatalog.getState().refresh();
  await ui.useSystemSkillsCatalog.getState().loadContent("poteto-mode");
  assert.ok(ui.useSystemSkillsCatalog.getState().contentById["poteto-mode"], "poteto-mode re-cached before non-ready check");
  fetchHook = async (body, send) => {
    const res = await send();
    if (body?.cmd === "list_system_skills") {
      const payload = await res.json();
      payload.status = { kind: "unavailable", reason: "simulated_unavailable" };
      return new Response(JSON.stringify(payload), { status: res.status, headers: res.headers });
    }
    return res;
  };
  await ui.useSystemSkillsCatalog.getState().refresh();
  assert.deepEqual(ui.useSystemSkillsCatalog.getState().contentById, {}, "non-ready status clears stale contentById");
  fetchHook = null;

  // Content error isolation: error on invalid skillId binds to contentErrorId and never bleeds onto another skill.
  await ui.useSystemSkillsCatalog.getState().refresh();
  await ui.useSystemSkillsCatalog.getState().loadContent("poteto-mode");
  const missing = await ui.useSystemSkillsCatalog.getState().loadContent("nonexistent-skill-xyz");
  assert.equal(missing, null);
  assert.equal(ui.useSystemSkillsCatalog.getState().contentLoadingId, null);
  assert.equal(ui.useSystemSkillsCatalog.getState().contentErrorId, "nonexistent-skill-xyz");
  assert.notEqual(ui.useSystemSkillsCatalog.getState().contentError, null);
  await ui.useSystemSkillsCatalog.getState().loadContent("poteto-mode");
  assert.equal(ui.useSystemSkillsCatalog.getState().contentErrorId, null);
  assert.equal(ui.useSystemSkillsCatalog.getState().contentError, null);
});

test("[SYSTEM-SKILLS-E2E] /skills system tab, persistence across reload, use-in-chat, and Composer /skill: & @skill: work in Chromium", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("No isolated Chromium available");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-system-skills-e2e-"));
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
  await client.command("create_conversation", { title: "System skills thread", activeModel: BENCH_MODEL });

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
  const clearComposer = async (label) => {
    await js('new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))');
    await js(`(() => {
      const el = document.querySelector(".workspace-composer textarea");
      el.focus();
      el.select();
    })()`);
    await page.call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    await until(() => js('document.querySelector(".workspace-composer textarea")?.value === ""'), label);
  };
  const pressEnter = async () => {
    await page.call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  };

  await selectHistoryItem(page, "System skills thread");
  await clickElement(page, 'aside [data-tool-entry="skills"]');
  await until(
    () => js('location.pathname === "/skills" && document.querySelector("[data-testid=entity-view]")?.textContent.includes("我的技能 (0)") && document.querySelector("[data-testid=entity-view]")?.textContent.includes("代码审查与风险审计")'),
    "fresh /skills shows My skills (0) and auto-selects first starter template",
  );
  await until(
    () => js('document.querySelector("[data-testid=skills-tab-system]")?.textContent?.includes("系统技能 (60)")'),
    "System tab reports 60 bundled skills",
  );

  await clickElement(page, '[data-testid="skills-tab-system"]');
  await until(
    () => js('!!document.querySelector("[data-testid=system-skills-controls]") && !!document.querySelector("[data-testid=system-skill-row-poteto-mode]") && !!document.querySelector("[data-testid=system-skill-row-architect]")'),
    "System tab renders controls, poteto-mode, and architect rows",
  );
  const entityText = await js('document.querySelector("[data-testid=entity-view]")?.textContent ?? ""');
  assert.equal(/\bharness\b/i.test(entityText), false, "System skills UI must contain zero banned harness term in DOM");

  await clickElement(page, '[data-testid="system-skill-row-poteto-mode"] button');
  await until(
    () => js('document.querySelector("[data-testid=system-skill-markdown]")?.textContent?.includes("# Poteto mode")'),
    "clicking poteto-mode lazily loads real SKILL.md markdown",
  );
  await until(
    () => js('document.querySelector("[data-testid=system-skill-route-badge]")?.textContent?.includes("自动路由入口") && !!document.querySelector("[data-testid=system-skill-ref-count]")'),
    "poteto-mode shows honest auto-routed entry badge and bundled reference count",
  );
  await clickElement(page, '[data-testid="system-skill-fork"]');
  await until(
    () => js(`(() => {
      const inputs = [...document.querySelectorAll("[data-testid=entity-view] input")];
      const promptTa = document.querySelector('[data-testid="entity-view"] textarea[rows="6"]');
      return inputs.some((i) => i.value === "poteto-mode")
        && Boolean(promptTa?.value.includes("# Poteto mode"))
        && !promptTa?.value.startsWith("---");
    })()`),
    "clicking fork opens editor prefilled with poteto-mode title and frontmatter-stripped SKILL.md",
  );
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.trim() === "取消");
    btn?.click();
  })()`);
  await until(
    () => js('!!document.querySelector("[data-testid=system-skill-detail]")'),
    "cancelling fork returns to system skill detail",
  );

  await clickElement(page, '[data-testid="system-auto-route-control"] [role="switch"]');
  await until(
    () => js('document.querySelector("[data-testid=system-auto-route-control] [role=switch]")?.getAttribute("aria-checked") === "false" && document.querySelector("[data-testid=system-skill-route-badge]")?.textContent?.includes("仅 /skill: 手动触发")'),
    "auto-route switch toggles OFF and badge reflects manual /skill: only",
  );

  await page.call("Page.reload", {});
  await until(
    () => js('location.pathname === "/skills" && document.querySelector("[data-testid=skills-tab-system]")?.textContent?.includes("系统技能 (60)")'),
    "page reloads back to /skills with 60 system skills",
  );
  await clickElement(page, '[data-testid="skills-tab-system"]');
  await until(
    () => js('document.querySelector("[data-testid=system-auto-route-control] [role=switch]")?.getAttribute("aria-checked") === "false"'),
    "auto-route OFF state persists across page reload",
  );
  await clickElement(page, '[data-testid="system-auto-route-control"] [role="switch"]');
  await until(
    () => js('document.querySelector("[data-testid=system-auto-route-control] [role=switch]")?.getAttribute("aria-checked") === "true"'),
    "auto-route switch restores back ON",
  );

  await clickElement(page, '[data-testid="system-skill-row-poteto-mode"] button');
  await until(
    () => js('document.querySelector("[data-testid=system-skill-use-in-chat]")?.textContent?.includes("在对话中使用")'),
    "Use in chat CTA renders in zh-CN",
  );
  await clickElement(page, '[data-testid="system-skill-use-in-chat"]');
  await until(
    () => js('location.pathname === "/" && document.querySelector(".workspace-composer textarea")?.value === "/skill:poteto-mode "'),
    "clicking 在对话中使用 closes /skills and inserts /skill:poteto-mode into Composer",
  );

  await clearComposer("composer cleared before /skill:arch");
  await page.call("Input.insertText", { text: "/skill:arch" });
  await until(
    () => js('!!document.querySelector(\'[data-testid="mention-item-system-skill:architect"]\')'),
    "typing /skill:arch opens slash popup showing architect",
  );
  await pressEnter();
  await until(
    () => js('document.querySelector(".workspace-composer textarea")?.value === "/skill:architect "'),
    "selecting architect from slash popup inserts /skill:architect ",
  );

  await clearComposer("composer cleared before @skill:arch");
  await page.call("Input.insertText", { text: "review @skill:arch" });
  await until(
    () => js('!!document.querySelector(\'[data-testid="mention-item-system-skill:architect"]\')'),
    "typing @skill:arch opens @ mention popup showing architect",
  );
  await pressEnter();
  await until(
    () => js('document.querySelector(".workspace-composer textarea")?.value === "review @skill:architect "'),
    "selecting architect from @ popup inserts @skill:architect ",
  );

  // Fork architect, save custom override, verify Edit my override protects edits & @skill:arch finds user override
  await clickElement(page, 'aside [data-tool-entry="skills"]');
  await until(() => js('location.pathname === "/skills"'), "re-opened /skills");
  await clickElement(page, '[data-testid="skills-tab-system"]');
  await clickElement(page, '[data-testid="system-skill-row-architect"] button');
  await until(
    () => js('document.querySelector("[data-testid=system-skill-route-badge]")?.textContent?.includes("自动路由 + /skill:") && !document.querySelector("[data-testid=system-skill-fork]")?.disabled'),
    "architect shows honest task auto-route badge and enabled fork button",
  );
  await clickElement(page, '[data-testid="system-skill-fork"]');
  await until(
    () => js('!!document.querySelector(\'[data-testid="entity-view"] textarea[rows="6"]\')'),
    "architect fork editor opens",
  );
  await js(`(() => {
    const ta = document.querySelector('[data-testid="entity-view"] textarea[rows="6"]');
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set;
    setter.call(ta, "MY CUSTOM ARCHITECT OVERRIDE");
    ta.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.trim() === "保存技能");
    btn?.click();
  })()`);
  await until(
    () => js('document.querySelector("[data-testid=skills-tab-mine]")?.textContent?.includes("我的技能 (1)")'),
    "forked architect saved into My skills (1)",
  );
  await clickElement(page, '[data-testid="skills-tab-system"]');
  await clickElement(page, '[data-testid="system-skill-row-architect"] button');
  await until(
    () => js('document.querySelector("[data-testid=system-skill-edit-override]")?.textContent?.includes("编辑我的覆盖版本") && !document.querySelector("[data-testid=system-skill-fork]")'),
    "existing user override replaces Fork button with Edit my override",
  );
  await clickElement(page, '[data-testid="system-skill-edit-override"]');
  await until(
    () => js('document.querySelector(\'[data-testid="entity-view"] textarea[rows="6"]\')?.value === "MY CUSTOM ARCHITECT OVERRIDE"'),
    "clicking Edit my override preserves user edits instead of overwriting with bundled markdown",
  );
  await js(`(() => {
    const btn = [...document.querySelectorAll('[data-testid="entity-view"] button')].find((b) => b.textContent?.trim() === "取消");
    btn?.click();
  })()`);
  await clickElement(page, '[data-testid="system-skill-use-in-chat"]');
  await until(() => js('location.pathname === "/"'), "returned to chat workspace");
  await clearComposer("composer cleared before @skill:arch on forked user skill");
  await page.call("Input.insertText", { text: "check @skill:arch" });
  await until(
    () => js('!!document.querySelector(\'[data-testid="mention-item-preset:architect"]\') && !document.querySelector(\'[data-testid="mention-item-system-skill:architect"]\')'),
    "typing @skill:arch after forking finds user preset and hides shadowed system skill",
  );

  assert.deepEqual(errors, [], "zero uncaught runtime errors");
});
