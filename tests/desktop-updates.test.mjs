import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, startTestChromium, until } from "./helpers/chromium.mjs";

const outDir = path.resolve(".test-cache/desktop-updates");
const { desktopUpdaterForRuntime, initialUpdateState, reduceUpdate, isUpdateEndpoint, pendingSourceChange } =
  await bundleAndImport(outDir, "src/features/settings/desktopUpdateFlow.ts", "updates.mjs");
const endpoint = "https://updates.example.org/{{target}}/{{arch}}/{{bundle_type}}";
const info = { enabled: true, defaultEndpoint: endpoint, customEndpoint: null, sourceError: null, packageKind: "native" };
const configured = () => reduceUpdate(initialUpdateState(), { type: "configured", info });
const found = (s, version) => reduceUpdate(s, { type: "checked", generation: s.generation, release: { version, notes: "Release notes" } });
const check = s => reduceUpdate(s, { type: "check" });

test("DESK-UPDATE: a check never installs; deferral silences only the same release; installation requires review", () => {
  const checking = check(configured());
  assert.equal(checking.phase, "checking");
  assert.equal(check(checking), checking);
  const available = found(checking, "0.2.0");
  assert.equal(available.notice, true);
  assert.equal(reduceUpdate(available, { type: "install" }), available);
  const later = reduceUpdate(available, { type: "defer" });
  assert.equal(later.notice, false);
  const same = found(check(later), "0.2.0");
  assert.equal(same.notice, false);
  assert.equal(same.release.version, "0.2.0");
  const newer = found(check(same), "0.3.0");
  assert.equal(newer.notice, true);
  const reviewing = reduceUpdate(newer, { type: "review" });
  const installing = reduceUpdate(reviewing, { type: "install" });
  assert.equal(installing.phase, "installing");
  assert.equal(check(installing), installing);
  assert.equal(reduceUpdate(installing, { type: "save" }), installing);
  assert.equal(reduceUpdate(installing, { type: "installed", generation: installing.generation }).phase, "restarting");
});

test("DESK-UPDATE: an empty feed result is quiet; failed installs can be checked again; stale checks cannot replace a new source", () => {
  const first = check(configured());
  const latest = reduceUpdate(first, { type: "checked", generation: first.generation, release: null });
  assert.equal(latest.phase, "current");
  assert.equal(latest.notice, false);
  const saving = reduceUpdate(first, { type: "save" });
  const next = reduceUpdate(saving, { type: "saved", generation: saving.generation, custom: "https://second.example/release" });
  const second = check(next);
  assert.equal(reduceUpdate(second, { type: "checked", generation: first.generation, release: {version: "old",notes:null} }), second);
  assert.equal(reduceUpdate(second, { type: "failed", generation: first.generation, error:"stale error"}), second);
  const unmounted = reduceUpdate(second, { type: "reset" });
  assert.equal(reduceUpdate(unmounted, { type: "checked", generation: second.generation, release: { version: "late", notes: null } }), unmounted);
  const checkingFailed = reduceUpdate(second, { type: "failed", generation: second.generation, error: "unreachable" });
  assert.equal(checkingFailed.error, "unreachable");
  const available = found(check(checkingFailed), "0.2.0");
  const installing = reduceUpdate(reduceUpdate(available, {type:"review"}), {type:"install"});
  const failed = reduceUpdate(installing, {type:"failed", generation:installing.generation, error:"signature verification failed"});
  assert.equal(failed.release, null);
  assert.equal(failed.error, "signature verification failed");
  assert.equal(failed.notice, false);
  assert.equal(check(reduceUpdate(failed, {type:"defer"})).phase, "checking");
});

test("DESK-UPDATE: a fresh WebView reads the native source; failed or obsolete saves preserve the effective source", () => {
  const customEndpoint = "https://publisher.example/feed";
  const fresh = reduceUpdate(initialUpdateState(), {type:"configured",info:{...info,defaultEndpoint:null,customEndpoint}});
  assert.equal(check(fresh).phase,"checking");
  const editing = reduceUpdate(check(fresh), {type:"save"});
  assert.equal(editing.phase,"saving");
  assert.equal(check(editing),editing);
  assert.equal(reduceUpdate(editing,{type:"save"}),editing);
  const failed = reduceUpdate(editing, {type:"failed",generation:editing.generation,error:"permission denied"});
  assert.equal(failed.info.customEndpoint,customEndpoint);
  assert.equal(failed.error,"permission denied");
  const retry = reduceUpdate(failed,{type:"save"});
  const newerSession = reduceUpdate(retry,{type:"reset"});
  assert.equal(reduceUpdate(newerSession,{type:"saved",generation:retry.generation,custom:null}),newerSession);
  const cleared = reduceUpdate(retry,{type:"saved",generation:retry.generation,custom:null});
  assert.equal(cleared.info.customEndpoint,null);
  assert.equal(check(cleared),cleared);
});

test("DESK-UPDATE: corrupt preferences suppress fallback checks until a native clear or replacement succeeds", () => {
  const fresh = reduceUpdate(initialUpdateState(), {type:"configured", info:{...info, customEndpoint:null, sourceError:"damaged file"}});
  assert.equal(check(fresh), fresh);
  assert.equal(pendingSourceChange(fresh, ""), "clear");
  assert.equal(pendingSourceChange(fresh, "https://updates.example.org/repaired"), "save");
  const saving = reduceUpdate(fresh, {type:"save"});
  const failed = reduceUpdate(saving, {type:"failed",generation:saving.generation,error:"write denied"});
  assert.equal(failed.info.sourceError,"damaged file");
  assert.equal(check(failed),failed);
  for (const custom of [null, "https://updates.example.org/repaired"]) {
    const retry = reduceUpdate(failed,{type:"save"});
    const repaired = reduceUpdate(retry,{type:"saved",generation:retry.generation,custom});
    assert.equal(repaired.info.customEndpoint,custom);
    assert.equal(repaired.info.sourceError,null);
    assert.equal(pendingSourceChange(repaired,custom ?? ""),null);
    assert.equal(check(repaired).phase,"checking");
  }
});

test("DESK-UPDATE: section and drawer share the edited source through save, failure and discard", () => {
  const source = "https://new.example/releases.json";
  const edit = reduceUpdate(configured(), { type: "edit", value: source });
  assert.equal(edit.draft, source);
  assert.equal(edit.info.customEndpoint, null);
  const saving = reduceUpdate(edit, { type: "save" });
  assert.equal(reduceUpdate(saving, { type: "edit", value: "https://other.example" }), saving);
  const failed = reduceUpdate(saving, { type: "failed", generation: saving.generation, error: "disk read-only" });
  assert.equal(failed.draft, source);
  const discarded = reduceUpdate(failed, { type: "discardDraft" });
  assert.equal(discarded.draft, null);
  assert.equal(discarded.info.customEndpoint, null);
  const retried = reduceUpdate(failed, { type: "save" });
  const saved = reduceUpdate(retried, { type: "saved", generation: retried.generation, custom: source });
  assert.equal(saved.draft, null);
  assert.equal(saved.info.customEndpoint, source);
});

test("DESK-UPDATE: only native distributions with a key and HTTPS source can check", () => {
  assert.equal(desktopUpdaterForRuntime(), null);
  assert.equal(isUpdateEndpoint(endpoint), true);
  for (const url of ["http://local/update", "https:relative", "https://user:pw@example.com/feed", "https://example.com/#fragment"]) {
    assert.equal(isUpdateEndpoint(url), false);
  }
  for(const unavailable of [{...info, enabled:false}, {...info, packageKind:"packageManager"}, {...info, defaultEndpoint:null}]) {
    const s = reduceUpdate(initialUpdateState(), {type:"configured", info:unavailable});
    assert.equal(check(s), s);
  }
  const withOverride = reduceUpdate(initialUpdateState(), {type:"configured", info:{...info,defaultEndpoint:null,customEndpoint:endpoint}});
  assert.equal(check(withOverride).phase,"checking");
  const saving = reduceUpdate(withOverride,{type:"save"});
  const reset = reduceUpdate(saving,{type:"saved",generation:saving.generation,custom:null});
  assert.equal(check(reset), reset);
});

// The Settings drawer driven like a user would: real server, real SQLite, the production bundle in
// a real Chromium; keys and clicks are real input events. `run` gets the page and helpers; a
// saved global rule is already in place.
async function withSettingsPage(t, run) {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-settings-close-"));
  let server, browser;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata") });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    const DIALOG = '[role="dialog"][aria-label="Settings"]';
    const js = (expression) => page.evaluate(expression);
    const rules = `document.querySelector(${JSON.stringify(DIALOG)})?.querySelector("textarea")`;
    const instructionsTab = `${DIALOG} [data-testid=settings-nav-instructions]`;
    const ctrlComma = () => pressKey(page, ",", "Comma", 2);
    // One Ctrl+, as soon as the Settings entry is on screen must open Settings; no second press.
    // The rules editor is in Instructions; General holds the desktop update source.
    const open = async () => {
      await until(() => js(`!document.querySelector(${JSON.stringify(DIALOG)}) && !!document.querySelector('button[aria-label="Toggle settings"]')`),
        "Settings must be closed and its entry shown before Ctrl+,");
      await ctrlComma();
      await until(() => js(`!!document.querySelector(${JSON.stringify(DIALOG)})`), "A single Ctrl+, must open Settings");
      await clickElement(page, instructionsTab);
      await until(() => js(`!!${rules}`), "Instructions must show the rules editor");
    };
    const closed = () => until(() => js(`!document.querySelector(${JSON.stringify(DIALOG)})`), "Settings must close");
    const fill = async (value) => {
      await js(`${rules}.focus(), ${rules}.select()`);
      await page.call("Input.insertText", { text: value });
      await until(() => js(`${rules}.value === ${JSON.stringify(value)}`), "The rules editor must contain the typed draft");
    };
    const home = () => page.call("Page.navigate", { url: server.baseUrl });

    await home();
    await open();
    const saved = "Saved rule before testing dismissal";
    await fill(saved);
    await clickButton(page, DIALOG, "Save Changes");
    await closed();
    await run({ page, js, DIALOG, rules, saved, ctrlComma, escape: () => pressKey(page, "Escape", "Escape"), open, closed, fill, home });
  } finally {
    await browser?.stop();
    await server?.stop();
    await rm(dir, { recursive: true, force: true });
  }
}

// PLAT-UPDATE-01: every way of closing Settings goes through the one close gate.
test("[PLAT-UPDATE-01] every Settings close entry point keeps an unsaved draft until it is explicitly discarded", (t) =>
  withSettingsPage(t, async ({ page, js, DIALOG, rules, saved, ctrlComma, escape, open, closed, fill, home }) => {
    const confirmShown = () => js(`[...(document.querySelector(${JSON.stringify(DIALOG)})?.querySelectorAll('[role="alert"] button') ?? [])].some((b) => b.textContent.trim() === "Discard")`);
    for (const [name, dismiss] of [
      ["Ctrl+,", ctrlComma],
      ["Escape", escape],
      // While Settings is open its modal backdrop covers the sidebar, so a click where the user sees the
      // Settings entry reaches the backdrop, not the entry's own handler (that path is Ctrl+, above).
      ["click at the Settings entry's position, which hits the backdrop", async () => {
        const point = await js(`(() => { const r = document.querySelector('button[aria-label="Toggle settings"]').getBoundingClientRect();
          return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await until(() => js(`document.elementFromPoint(${point.x}, ${point.y}) === document.querySelector(${JSON.stringify(DIALOG)})?.parentElement`),
          "the modal backdrop must cover the Settings entry");
        for (const type of ["mousePressed", "mouseReleased"]) {
          await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
        }
      }],
      ["backdrop", async () => {
        const point = await js(`({ x: 8, y: innerHeight / 2 })`);
        assert.equal(await js(`document.elementFromPoint(${point.x}, ${point.y}) === document.querySelector(${JSON.stringify(DIALOG)}).parentElement`), true);
        for (const type of ["mousePressed", "mouseReleased"]) {
          await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
        }
      }],
      ["header Close", () => clickButton(page, DIALOG, "Close")],
      ["footer Cancel", () => clickButton(page, DIALOG, "Cancel")],
    ]) {
      await t.test(name, async () => {
        // A fresh document reads the rule back from the real server's SQLite.
        await home();
        await open();
        assert.equal(await js(`${rules}.value`), saved);
        const draft = `Unsaved ${name} rule`;
        await fill(draft);
        await dismiss();
        await until(confirmShown, `${name} must ask before dropping the draft`);
        assert.equal(await js(`${rules}?.value`), draft, `${name} must leave the draft in place`);
        // A second Escape while asking keeps asking; it must not close.
        await escape();
        await until(confirmShown, "A repeated Escape must keep the unsaved-changes question");
        await clickButton(page, DIALOG, "Keep Editing");
        await until(async () => !(await confirmShown()) && await js(`${rules}?.value === ${JSON.stringify(draft)}`),
          "Keep Editing must return to the draft");
        await escape();
        await until(confirmShown, "Escape must ask again");
        await clickButton(page, `${DIALOG} [role="alert"]`, "Discard");
        await closed();
        await open();
        assert.equal(await js(`${rules}.value`), saved, "Discard restores the saved rule");
        await ctrlComma();
        await closed();
      });
    }
  }));

// SETTINGS-REOPEN-01: Settings stays mounted while closed; reopening it must never render the
// draft that was just discarded, not even for the frame before the saved settings are copied in.
test("[SETTINGS-REOPEN-01] reopening Settings after Discard never shows the discarded draft", (t) =>
  withSettingsPage(t, async ({ page, js, DIALOG, rules, saved, escape, open, closed, fill }) => {
    // Record the rules editor's value the moment it is inserted, before any later effect runs.
    await js(`window.__firstRules = []; new MutationObserver(() => {
      const el = ${rules};
      if (el && !el.__seen) { el.__seen = true; window.__firstRules.push(el.value); }
    }).observe(document.body, { childList: true, subtree: true }), true`);
    for (let round = 0; round < 3; round++) {
      await open();
      await fill(`Discarded draft ${round}`);
      await escape();
      await clickButton(page, `${DIALOG} [role="alert"]`, "Discard");
      await closed();
      await open();
      await until(() => js(`window.__firstRules.length === ${2 * round + 2}`), "the reopened editor must be recorded");
      assert.equal(await js(`window.__firstRules[${2 * round + 1}]`), saved, `round ${round}: the reopened editor first showed the discarded draft`);
      await escape();
      await closed();
    }
  }));
