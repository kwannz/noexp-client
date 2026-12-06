// CREAO-03: a `/` at the start of a draft line finds saved skills and the local commands. The trigger,
// the skill matcher and the command lookup run as the real modules in Node; the real Composer runs in
// an isolated headless Chromium with the real stylesheet, driven by real key and text input.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { pathToFileURL } from "node:url";
import { chromiumExecutable, clickButton, clickElement, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport, bundleBrowserIife, loadTestTailwindCss } from "./helpers/ssr.mjs";

const OUT_DIR = path.resolve(".test-cache/creao-composer-commands");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

const skill = (id, title, tags, extra = {}) => ({
  id, title, subtitle: "", icon: "", systemPrompt: "Summarize the release notes.", enabledTools: [], defaultModel: "",
  category: "custom", tags, version: "1", recommendedRole: null, allowedTools: [], checklist: [], usageCount: 0,
  updatedAt: "2026-12-02T00:00:00Z", ...extra,
});

test("[CREAO-03] only a slash that starts a line opens the menu, and choosing consumes just that token", async () => {
  const helpers = await bundleAndImport(OUT_DIR, "src/core/skillHelpers.ts", "skillHelpers.mjs");
  const draft = "First paragraph\n  /rel Original ending";
  const caret = draft.indexOf(" Original");
  const token = helpers.findComposerTrigger(draft, caret);
  assert.deepEqual(token, { marker: "/", query: "rel", start: caret - 4, end: caret });
  assert.equal(draft.slice(0, token.start) + draft.slice(token.end), "First paragraph\n   Original ending");
  assert.deepEqual(helpers.findComposerTrigger("/"), { marker: "/", query: "", start: 0, end: 1 });
  assert.equal(helpers.findComposerTrigger("1 / 2"), null);
  assert.equal(helpers.findComposerTrigger("/tmp/project"), null);
  assert.equal(helpers.findComposerTrigger("see https://example.org/read"), null);
  assert.equal(helpers.findComposerTrigger("user@host"), null);
  assert.deepEqual(helpers.findComposerTrigger("Apply @thi"), { marker: "@", query: "thi", start: 6, end: 10 });

  const brief = skill("local-123", "Release brief", ["handoff"]);
  for (const word of ["local-123", "HANDOFF", "release", "notes"]) {
    assert.equal(helpers.matchesSkillQuery(brief, word), true, word);
  }
  assert.equal(helpers.matchesSkillQuery(brief, "nonexistent"), false);
  assert.equal(helpers.matchesSkillQuery(brief, "  "), true, "an empty query lists every skill");

  // The skills library filters through the same matcher, so an ID finds a skill there too.
  const library = await bundleAndImport(OUT_DIR, "src/features/skills/skillLogic.ts", "skillLogic.mjs");
  assert.deepEqual(library.filterSkills([brief, skill("other", "Other", [])], { query: "LOCAL-123" }).map((s) => s.id), ["local-123"]);
});

test("[CREAO-03] a command typed or pasted on the caret's line is found, and inline or nested slashes are not", async () => {
  const { composerCommands, findDraftCommand } = await bundleAndImport(
    OUT_DIR, "src/features/chat/composerCommands.ts", "composerCommands.mjs");
  const ran = [];
  const commands = composerCommands({ onOpenSlides: () => ran.push("slides"), onOpenWorkflows: () => ran.push("workflow") });
  const found = findDraftCommand("Original\n/slide outline", commands);
  assert.equal(found.command.name, "/slide");
  assert.equal(found.remainingDraft, "Original\noutline");
  assert.equal(findDraftCommand("  /WORKFLOW", commands).command.name, "/workflow");
  assert.equal(findDraftCommand("  /WORKFLOW", commands).remainingDraft, "  ");
  assert.equal(findDraftCommand("/workflow/notes", commands), null);
  assert.equal(findDraftCommand("Use /slide in the example.", commands), null);
  assert.equal(findDraftCommand("/slides", commands), null);
  const unavailable = findDraftCommand("/slide", composerCommands({}));
  assert.equal(unavailable.command.name, "/slide");
  assert.equal(unavailable.command.run, undefined, "a command whose surface is missing is found but cannot run");
  assert.deepEqual(ran, []);
  // CREAO-INT-02: /compact is a command only where the send path compacts: on the draft's first
  // non-blank line. On a later line it is ordinary text, as the send path sends it.
  assert.equal(findDraftCommand("\n  /compact focus on X", commands).command.name, "/compact");
  assert.equal(findDraftCommand("notes\n/compact focus on X", commands), null);
  assert.equal(findDraftCommand("/COMPACT", commands), null);
});

const HARNESS = `
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { Composer } from "@/features/chat/Composer";

const w = window as unknown as { events: unknown[]; windowEscapes: number };
w.events = [];
w.windowEscapes = 0;
// Stands in for the app's window-level Escape handling (drawers, split pane, sidebar).
window.addEventListener("keydown", (e) => { if (e.key === "Escape") w.windowEscapes += 1; });
const skill = (id: string, title: string, tags: string[]) => ({ ...${JSON.stringify(skill("", "", []))}, id, title, tags });
const skills = [skill("local-123", "Release brief", ["handoff"]), skill("sql-audit", "SQL Audit", ["database"])];

function Harness({ name, actions, streaming = false }: { name: string; actions: boolean; streaming?: boolean }) {
  const [value, setValue] = useState("");
  const [effort, setEffort] = useState("default");
  const record = (event: string, detail?: unknown) => w.events.push({ composer: name, event, detail });
  return (
    <div id={name} style={{ width: 760, paddingTop: 360 }}>
      <Composer
        {...({
          value, onChange: (next: string) => { setValue(next); },
          attachments: [], onAddAttachments() {}, onRemoveAttachment() {}, enableBrowser: false, onToggleBrowser() {},
          presets: skills, spaces: [], activePreset: null,
          onSelectPreset: (preset: { id: string }) => record("skill", preset.id), onClearPreset() {},
          isStreaming: streaming, isEnhancing: false, harnessPhase: streaming ? "streaming" : "idle", phaseDetail: null, onEnhancePrompt() {},
          onSend: () => record("send", value),
          onQueueSend: streaming ? () => record("queue", value) : undefined,
          onInjectNow: streaming ? () => record("inject", value) : undefined,
          onCancel() {},
          reasoningEffort: effort,
          onChangeReasoningEffort: actions ? (next: string) => { setEffort(next); record("effort", next); } : undefined,
          onOpenSlides: actions ? () => record("slides", value) : undefined,
          onOpenWorkflows: actions ? () => record("workflow", value) : undefined,
        } as never)}
      />
      <output data-draft>{value}</output>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <I18nProvider>
    <Harness name="with" actions />
    <Harness name="without" actions={false} />
    <Harness name="streaming" actions streaming />
  </I18nProvider>,
);
`;

async function buildPage(dir) {
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "composer-entry.tsx");
  await writeFile(entry, HARNESS);
  await bundleBrowserIife(entry, { outFile: path.join(dir, "composer.js"), globalName: "ComposerHarness" });
  await writeFile(path.join(dir, "composer.css"), await loadTestTailwindCss());
  const html = path.join(dir, "composer.html");
  await writeFile(
    html,
    `<!doctype html><html class="light" data-theme-preset="paper"><head><meta charset="utf-8"><link rel="stylesheet" href="composer.css"></head>` +
      `<body><div id="root"></div><script src="composer.js"></script></body></html>`,
  );
  return pathToFileURL(html).href;
}

const KEYS = { Enter: 13, Escape: 27, ArrowDown: 40, Tab: 9 };
async function press(page, key) {
  for (const type of ["rawKeyDown", "keyUp"]) {
    await page.call("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: KEYS[key] });
  }
  // A choice puts the caret back on the next frame; the next typed text comes after it, as a person's would.
  await page.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
}
async function type(page, root, text) {
  await page.evaluate(`document.querySelector('#${root} textarea').focus()`);
  await page.call("Input.insertText", { text });
}
async function clear(page, root) {
  await page.evaluate(`(() => { const box = document.querySelector('#${root} textarea'); box.focus(); box.select(); })()`);
  await page.call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
}
const draftOf = (page, root) => page.evaluate(`document.querySelector('#${root} [data-draft]').textContent`);
const options = (page, root) => page.evaluate(
  `[...document.querySelectorAll('#${root} [role=listbox] [role=option]')].map((o) => o.querySelector('[data-label]').textContent)`);
const takeEvents = (page) => page.evaluate("window.events.splice(0)");

test("[CREAO-03] in the real composer a line-start slash finds saved skills and opens local surfaces without sending", { timeout: 180_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-composer-commands-"));
  let browser;
  let bodyError;
  try {
    const url = await buildPage(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await until(() => page.evaluate(`!!document.querySelector('#with textarea')`), "the composer renders");

    // A bare slash lists the available commands first, then every saved skill.
    await type(page, "with", "/");
    await until(async () => (await options(page, "with")).length === 7, "the slash menu lists commands and skills");
    assert.deepEqual(await options(page, "with"), ["/slide", "/workflow", "/undo", "/redo", "/compact", "Release brief", "SQL Audit"]);
    assert.equal(await page.evaluate(`document.querySelector('#with textarea').getAttribute('aria-controls')`),
      await page.evaluate(`document.querySelector('#with [role=listbox]').id`));

    // A skill is found by its tag; choosing it applies the skill and removes only the typed token.
    await clear(page, "with");
    await type(page, "with", "Keep this line\n/hand");
    await until(async () => (await options(page, "with")).join() === "Release brief", "the tag finds the skill");
    await press(page, "Enter");
    await until(async () => (await draftOf(page, "with")) === "Keep this line\n", "only the token is consumed");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "skill", detail: "local-123" }]);
    assert.equal(await page.evaluate(`!!document.querySelector('#with [role=listbox]')`), false);

    // By ID, with the arrow keys.
    await clear(page, "with");
    await type(page, "with", "/");
    await until(async () => (await options(page, "with")).length === 7, "the menu reopens");
    await type(page, "with", "sql-");
    await until(async () => (await options(page, "with")).join() === "SQL Audit", "the ID finds the skill");
    await press(page, "Tab");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "skill", detail: "sql-audit" }]);

    // A command opens its surface locally; the rest of the draft stays and nothing is sent.
    await clear(page, "with");
    await type(page, "with", "Outline below\n/sli");
    await until(async () => (await options(page, "with")).join() === "/slide", "the command is listed");
    await press(page, "Enter");
    await until(async () => (await draftOf(page, "with")) === "Outline below\n", "the command token is consumed");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "slides", detail: "Outline below\n/sli" }]);

    // A pasted command with text after it runs through the Send button the same way.
    await clear(page, "with");
    await page.evaluate(`document.querySelector('#with textarea').focus()`);
    await page.call("Input.insertText", { text: "/workflow plan the release" });
    await press(page, "Escape");
    await clickButton(page, "#with", "Send message");
    await until(async () => (await draftOf(page, "with")) === "plan the release", "Send runs the command locally");
    assert.deepEqual((await takeEvents(page)).map((e) => e.event), ["workflow"]);

    // CREAO-INT-01: /compact comes from the same command list; choosing it writes it into the draft for
    // its instructions, and Enter hands the whole draft to the send path, which compacts (CTX-UX-01).
    await clear(page, "with");
    await type(page, "with", "/comp");
    await until(async () => (await options(page, "with")).join() === "/compact", "/compact is listed");
    await press(page, "Enter");
    await until(async () => (await draftOf(page, "with")) === "/compact ", "choosing /compact writes it into the draft");
    assert.deepEqual(await takeEvents(page), []);
    await type(page, "with", "keep the API notes");
    await press(page, "Enter");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "send", detail: "/compact keep the API notes" }]);

    // CREAO-INT-02: below the first line /compact would be sent as a message, so the menu does not offer it.
    await clear(page, "with");
    await type(page, "with", "notes\n/comp");
    await until(() => page.evaluate(`document.querySelector('#with [role=listbox]')?.textContent.includes('No matching skills or commands')`),
      "a later line offers no /compact");
    assert.deepEqual(await options(page, "with"), []);
    await press(page, "Escape");

    // No match: the menu says so and Enter does not send; after Escape, Enter sends the text as typed.
    await clear(page, "with");
    await type(page, "with", "/zzz");
    await until(() => page.evaluate(`document.querySelector('#with [role=listbox]')?.textContent.includes('No matching skills or commands')`),
      "the empty state is shown");
    await press(page, "Enter");
    assert.deepEqual(await takeEvents(page), []);
    assert.equal(await draftOf(page, "with"), "/zzz");
    await press(page, "Escape");
    assert.equal(await page.evaluate(`!!document.querySelector('#with [role=listbox]')`), false);
    await press(page, "Enter");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "send", detail: "/zzz" }]);

    // A path is ordinary text: no menu, Enter sends.
    await clear(page, "with");
    await type(page, "with", "/tmp/project");
    assert.equal(await page.evaluate(`!!document.querySelector('#with [role=listbox]')`), false);
    await press(page, "Enter");
    assert.deepEqual(await takeEvents(page), [{ composer: "with", event: "send", detail: "/tmp/project" }]);

    // Without the surfaces, the commands are not offered, and a typed command is not sent but explained.
    await type(page, "without", "/");
    await until(async () => (await options(page, "without")).length === 5, "only control commands and skills are listed");
    assert.deepEqual(await options(page, "without"), ["/undo", "/redo", "/compact", "Release brief", "SQL Audit"]);
    await type(page, "without", "slide");
    await press(page, "Escape");
    await press(page, "Enter");
    await until(() => page.evaluate(`document.querySelector('#without [role=status]')?.textContent.includes('/slide is not available here')`),
      "an unavailable command is explained");
    assert.deepEqual(await takeEvents(page), []);
    assert.equal(await draftOf(page, "without"), "/slide");

    // The @ menu keeps skills (Plan 01 Phase 9 alignment) and removes the duplicate @ego lite entry (UI-ERG-08).
    await clear(page, "without");
    await type(page, "without", "@");
    await until(() => page.evaluate(`!!document.querySelector('#without [data-testid="mention-item-preset:local-123"]')`), "@ lists skills");
    assert.equal(
      await page.evaluate(`!!document.querySelector('#without [data-testid="mention-item-tool:browser"]')`),
      false,
      "UI-ERG-08: @ menu must not duplicate the bottom ego lite browser toggle",
    );
    assert.equal(
      await page.evaluate(`!!document.querySelector('#without button[aria-label*="browser"]')`),
      true,
      "single bottom ego lite browser toggle stays present",
    );
    await clear(page, "without");
    await type(page, "without", "Ask @Release");
    await until(() => page.evaluate(`!!document.querySelector('#without [data-testid="mention-item-preset:local-123"]')`), "@ finds the skill");
    await press(page, "Enter");
    await until(async () => (await draftOf(page, "without")) === "Ask @local-123 ", "@ inserts the skill mention");
    assert.deepEqual(await takeEvents(page), [{ composer: "without", event: "skill", detail: "local-123" }]);

    // UI-ERG-08: skill inject notice and command notice share a single ComposerInlineNotice slot.
    await clear(page, "without");
    await clickElement(page, '#without [data-testid="composer-skill-trigger"]');
    await clickButton(page, '#without [data-testid="composer-skill-picker"]', "Apply + Checklist");
    await until(() => page.evaluate(`document.querySelectorAll('#without [data-testid="composer-inline-notice"]').length === 1`),
      "injecting a skill renders the single inline notice slot");
    assert.deepEqual(await takeEvents(page), [{ composer: "without", event: "skill", detail: "local-123" }]);
    await clear(page, "without");
    await type(page, "without", "/slide");
    await press(page, "Escape");
    await press(page, "Enter");
    await until(() => page.evaluate(`document.querySelector('#without [data-testid="composer-inline-notice"]')?.textContent.includes('/slide is not available here')`),
      "command notice replaces the skill notice inside the single inline notice slot");
    assert.equal(
      await page.evaluate(`document.querySelectorAll('#without [data-testid="composer-inline-notice"]').length`),
      1,
      "never renders two concurrent inline notices",
    );

    // Option A single-row composer invariant: left controls and right submit controls stay on one row.
    const singleRow = await page.evaluate(`(() => {
      const left = document.querySelector('#with [data-testid="composer-left-controls"]')?.getBoundingClientRect();
      const right = document.querySelector('#with [data-testid="composer-submit-controls"]')?.getBoundingClientRect();
      return left && right ? { dy: Math.abs(left.top - right.top), leftRight: left.right, rightLeft: right.left } : null;
    })()`);
    assert.ok(singleRow && singleRow.dy < 6 && singleRow.leftRight <= singleRow.rightLeft,
      `composer controls stay on one row without wrapping: ${JSON.stringify(singleRow)}`);

    // This page has no server, so the @ menu's MCP tool list (CREAO-06) fails; an @ with nothing
    // matching still shows that failure, and Escape closes it inside the composer. With the list
    // loaded, an @ with no match shows no menu: tests/creao-mcp-mentions-real.test.mjs covers that.
    await clear(page, "without");
    await type(page, "without", "ask @bob");
    await until(() => page.evaluate(`document.querySelector('#without [data-testid="composer-mention-status"]')?.textContent.startsWith("Could not load MCP tools")`),
      "the failed MCP tool list is shown");
    const escapes = () => page.evaluate("window.windowEscapes");
    const before = await escapes();
    await press(page, "Escape");
    assert.equal(await escapes(), before, "the failure's Escape stays in the composer");
    assert.equal(await page.evaluate(`!!document.querySelector('#without [role=listbox]')`), false);
    assert.equal(await page.evaluate(`document.querySelector('#without textarea').getAttribute('aria-controls')`), null);
    // While a menu is shown, Escape closes it and stays inside the composer.
    await clear(page, "without");
    await type(page, "without", "/");
    await until(async () => (await options(page, "without")).length === 5, "the slash menu is shown");
    const shown = await escapes();
    await press(page, "Escape");
    assert.equal(await escapes(), shown, "the menu's Escape does not reach the window");
    assert.equal(await page.evaluate(`!!document.querySelector('#without [role=listbox]')`), false);

    // UI-ERG-03: ReasoningEffortPill disables without onChange and closes on Escape and outside click.
    assert.equal(await page.evaluate(`document.querySelector('#without [data-testid="reasoning-effort-pill"]').disabled`), true,
      "ReasoningEffortPill is disabled when onChange is omitted");
    await clickElement(page, '#with [data-testid="reasoning-effort-pill"]');
    await until(() => page.evaluate(`!!document.querySelector('#with [data-testid="reasoning-effort-menu"]')`), "ReasoningEffortPill opens");
    const escBeforeEffort = await escapes();
    await press(page, "Escape");
    assert.equal(await page.evaluate(`!!document.querySelector('#with [data-testid="reasoning-effort-menu"]')`), false,
      "Escape closes ReasoningEffortPill menu");
    assert.equal(await escapes(), escBeforeEffort, "ReasoningEffortPill Escape does not bubble to window");
    await clickElement(page, '#with [data-testid="reasoning-effort-pill"]');
    await until(() => page.evaluate(`!!document.querySelector('#with [data-testid="reasoning-effort-menu"]')`), "ReasoningEffortPill reopens");
    await clickElement(page, "#with [data-draft]");
    await until(() => page.evaluate(`!document.querySelector('#with [data-testid="reasoning-effort-menu"]')`),
      "Clicking outside closes ReasoningEffortPill menu");

    // UI-ERG-04 & UI-ERG-08: streaming controls stay compact on one row (joined primary Queue + quick Interrupt + Stop)
    // and route local commands / /compact through submitDraft.
    await type(page, "streaming", "/slide outline");
    await press(page, "Escape");
    const streamingLayout = await page.evaluate(`(() => {
      const group = document.querySelector('#streaming [data-testid="composer-streaming-send-group"]');
      const queue = document.querySelector('#streaming button[aria-label="Queue message"]');
      const inject = document.querySelector('#streaming button[aria-label="Interrupt now"]');
      const stop = document.querySelector('#streaming button[aria-label="Stop response"]');
      if (!group || !queue || !inject || !stop) return null;
      const qr = queue.getBoundingClientRect(), ir = inject.getBoundingClientRect(), sr = stop.getBoundingClientRect();
      return {
        grouped: group.contains(queue) && group.contains(inject),
        sameRow: Math.abs(qr.top - ir.top) <= 2 && Math.abs(qr.top - sr.top) <= 2,
        compactInject: inject.textContent.trim() === "" && ir.width <= 40,
      };
    })()`);
    assert.deepEqual(streamingLayout, { grouped: true, sameRow: true, compactInject: true },
      `UI-ERG-08: streaming send controls must stay compact in a single joined pill beside Stop, got ${JSON.stringify(streamingLayout)}`);
    await clickElement(page, '#streaming button[aria-label="Queue message"]');
    await until(async () => (await draftOf(page, "streaming")) === "outline", "Enqueue button runs /slide locally instead of queuing");
    assert.deepEqual((await takeEvents(page)).map((e) => e.event), ["slides"]);

    await clear(page, "streaming");
    await type(page, "streaming", "/compact keep details");
    await press(page, "Escape");
    await clickElement(page, '#streaming button[aria-label="Queue message"]');
    assert.deepEqual(await takeEvents(page), [{ composer: "streaming", event: "send", detail: "/compact keep details" }]);

    await clear(page, "streaming");
    await type(page, "streaming", "/workflow plan");
    await press(page, "Escape");
    await clickElement(page, '#streaming button[aria-label="Interrupt now"]');
    await until(async () => (await draftOf(page, "streaming")) === "plan", "Inject button runs /workflow locally instead of injecting");
    assert.deepEqual((await takeEvents(page)).map((e) => e.event), ["workflow"]);
    assert.deepEqual(errors, []);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
