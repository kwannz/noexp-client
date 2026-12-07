// 职责：在真实 DOM 中验证 Dialog/ConfirmDeleteModal 的 portal、LIFO Escape、busy 吞没、背景点击隔离与删除后的焦点归还。
// 边界与依赖：隔离 Chromium、真实 React 组件与最小布局；不读取产品源码，不使用源码字符串断言。
// 核心不变量：仅最上层弹层处理 Escape；busy 弹层吞掉 Escape；关闭内层后焦点落回仍打开的外层弹层内。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { chromiumExecutable, clickElement, pressKey, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { bundleBrowserIife } from "./helpers/ssr.mjs";

const DIALOG = '[role="dialog"][aria-modal="true"]';
// esbuild resolves react, react-dom and react/jsx-runtime from the entry's own directory.
// Keep each inline entry inside the repo, but isolate it per run; the bundle and HTML still go to the temp dir.
const CACHE_DIR = path.resolve(".test-cache");

async function bundlePage(entryDir, outputDir) {
  const entry = path.join(entryDir, "modal-stack-entry.tsx");
  await writeFile(entry, [
    'import React, { useEffect, useRef, useState } from "react";',
    'import { createRoot } from "react-dom/client";',
    'import { Dialog } from "@/ui/primitives";',
    'import { ConfirmDeleteModal } from "@/ui/EntityDrawer";',
    'import { I18nProvider } from "@/core/i18n";',
    '',
    'function Harness() {',
    '  const [outer, setOuter] = useState(false);',
    '  const [inner, setInner] = useState(false);',
    '  const [busy, setBusy] = useState(false);',
    '  const [showDelete, setShowDelete] = useState(true);',
    '  const [stackDepth, setStackDepth] = useState(0);',
    '  const outerCloses = useRef(0);',
    '  const innerCloses = useRef(0);',
    '  const stackCloses = useRef([]);',
    '  useEffect(() => {',
    '    window.__modal = {',
    '      setBusy,',
    '      isBusy: () => busy,',
    '      hideDelete: () => setShowDelete(false),',
    '      getCounts: () => ({ outer: outerCloses.current, inner: innerCloses.current }),',
    '      reset: () => { setOuter(false); setInner(false); setBusy(false); setShowDelete(true); setStackDepth(0); outerCloses.current = 0; innerCloses.current = 0; stackCloses.current = []; },',
    '    };',
    '    window.__stack = {',
    '      open: (depth) => { stackCloses.current = []; setStackDepth(depth); },',
    '      getClosed: () => [...stackCloses.current],',
    '    };',
    '  }, [busy]);',
    '  return (',
    '    <>',
    '      <button type="button" data-testid="open-outer" onClick={() => setOuter(true)}>Open outer</button>',
    '      <Dialog open={outer} onClose={() => { outerCloses.current += 1; setOuter(false); }} ariaLabel="Outer dialog">',
    '        <button type="button" data-testid="open-inner" onClick={() => setInner(true)}>Open inner</button>',
    '        {showDelete && <button type="button" data-testid="delete-row" onClick={() => setInner(true)}>Delete row</button>}',
    '      </Dialog>',
    '      <ConfirmDeleteModal open={inner} busy={busy} title="Inner dialog"',
    '        onCancel={() => { innerCloses.current += 1; setInner(false); }}',
    '        onConfirm={() => { innerCloses.current += 1; setInner(false); }} />',
    '      {Array.from({ length: stackDepth }, (_, index) => (',
    '        <Dialog key={index} open onClose={() => { stackCloses.current.push(`Stack ${index + 1}`); setStackDepth(index); }} ariaLabel={`Stack ${index + 1}`}>',
    '          <button type="button">Stack focus {index + 1}</button>',
    '        </Dialog>',
    '      ))}',
    '    </>',
    '  );',
    '}',
    '',
    'const root = document.getElementById("root");',
    'if (root) createRoot(root).render(<I18nProvider><Harness /></I18nProvider>);',
  ].join("\n"));
  await bundleBrowserIife(entry, { outFile: path.join(outputDir, "modal-stack.js"), globalName: "ModalStackHarness" });
  const html = path.join(outputDir, "modal-stack.html");
  const css = "body{margin:0;font:14px sans-serif}.fixed{position:fixed}.inset-0{inset:0}[role=dialog]{position:relative;z-index:1;margin:80px auto;width:360px;background:#fff;padding:16px;border:1px solid #999}button{margin:4px}";
  await writeFile(html, `<!doctype html><style>${css}</style><body><div id="root"></div><script src="modal-stack.js"></script></body>`);
  return pathToFileURL(html).href;
}

test("[MODAL-STACK] portals, LIFO Escape, busy swallow, backdrop isolation and post-delete focus hold in a real DOM", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  await mkdir(CACHE_DIR, { recursive: true });
  await rm(path.join(CACHE_DIR, "modal-stack"), { recursive: true, force: true });
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-modal-stack-"));
  const entryDir = await mkdtemp(path.join(CACHE_DIR, "modal-stack-"));
  let browser;
  let bodyError;
  try {
    const url = await bundlePage(entryDir, dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    const js = (expression) => page.evaluate(expression);
    await until(() => js("!!window.__modal && !!window.__stack"), "modal test API ready");

    const labels = () => js(`[...document.querySelectorAll(${JSON.stringify(DIALOG)})].map((el) => el.getAttribute("aria-label"))`);
    const waitLabels = (expected) => until(async () => {
      const actual = await labels();
      return actual.length === expected.length && actual.every((value, index) => value === expected[index]) ? actual : false;
    }, `dialogs ${expected.join(", ")}`);
    const reset = async () => {
      await js("window.__modal.reset()");
      await waitLabels([]);
    };
    const pressEscape = () => pressKey(page, "Escape", "Escape");
    const openOuter = async () => {
      await clickElement(page, '[data-testid="open-outer"]');
      await waitLabels(["Outer dialog"]);
      await delay(50);
    };
    const openInner = async () => {
      await clickElement(page, '[data-testid="open-inner"]');
      await waitLabels(["Outer dialog", "Inner dialog"]);
      await delay(50);
    };

    // (a) Both portals are direct children of body; each dialog is nested in its own backdrop.
    await openOuter();
    await openInner();
    const portals = await js(`(() => {
      const check = (label) => {
        const dialog = document.querySelector('[aria-label="' + label + '"]');
        const backdrop = dialog?.parentElement;
        return !!dialog && !!backdrop && backdrop.parentElement === document.body;
      };
      return { outer: check("Outer dialog"), inner: check("Inner dialog") };
    })()`);
    assert.deepEqual(portals, { outer: true, inner: true }, "both dialogs mount through a portal under body");

    // (b) Escape reaches only the top dialog; a second Escape closes the outer one.
    await pressEscape();
    await waitLabels(["Outer dialog"]);
    assert.deepEqual(await js("window.__modal.getCounts()"), { outer: 0, inner: 1 }, "the first Escape closes only the inner modal");
    await pressEscape();
    await waitLabels([]);
    assert.deepEqual(await js("window.__modal.getCounts()"), { outer: 1, inner: 1 }, "the second Escape closes the outer modal");

    // IME-composing Escape belongs to the native candidate window: it must not be prevented or close a modal.
    await reset();
    await openOuter();
    await openInner();
    const ime = await js(`(() => {
      const target = document.querySelector('[aria-label="Inner dialog"] button') ?? document;
      const composing = new KeyboardEvent("keydown", { key: "Escape", isComposing: true, cancelable: true, bubbles: true });
      target.dispatchEvent(composing);
      const legacy = new KeyboardEvent("keydown", { key: "Escape", cancelable: true, bubbles: true });
      Object.defineProperty(legacy, "keyCode", { value: 229 });
      Object.defineProperty(legacy, "which", { value: 229 });
      target.dispatchEvent(legacy);
      return { composingPrevented: composing.defaultPrevented, legacyPrevented: legacy.defaultPrevented };
    })()`);
    assert.deepEqual(ime, { composingPrevented: false, legacyPrevented: false }, "IME Escape must not be default-prevented");
    await waitLabels(["Outer dialog", "Inner dialog"]);
    assert.deepEqual(await js("window.__modal.getCounts()"), { outer: 0, inner: 0 }, "IME Escape must close neither modal");

    // (c) A busy inner modal has no onClose: Escape is prevented/stopped and neither modal closes.
    await reset();
    await openOuter();
    await openInner();
    await js("window.__modal.setBusy(true)");
    await until(() => js("window.__modal.isBusy() === true"), "inner modal busy");
    await js(`window.__escapeAudit = { seen: 0, prevented: false, bubbled: 0 };
      document.addEventListener("keydown", (event) => {
        if (event.key !== "Escape") return;
        window.__escapeAudit.seen += 1;
        window.__escapeAudit.prevented = event.defaultPrevented;
      }, true);
      document.addEventListener("keydown", (event) => {
        if (event.key === "Escape") window.__escapeAudit.bubbled += 1;
      }, false);`);
    await pressEscape();
    await until(() => js("window.__escapeAudit.seen === 1"), "Escape audit observed");
    await delay(80);
    assert.deepEqual(await js("window.__escapeAudit"), { seen: 1, prevented: true, bubbled: 0 }, "busy Escape is prevented and does not bubble");
    await waitLabels(["Outer dialog", "Inner dialog"]);
    assert.deepEqual(await js("window.__modal.getCounts()"), { outer: 0, inner: 0 }, "neither modal closes while busy");

    // (d) A background mousedown on the inner backdrop closes only the inner modal.
    await reset();
    await openOuter();
    await openInner();
    const point = await js(`(() => {
      const inner = document.querySelector('[aria-label="Inner dialog"]');
      const x = 8;
      const y = innerHeight / 2;
      return { x, y, hit: !!inner && document.elementFromPoint(x, y) === inner.parentElement };
    })()`);
    assert.equal(point.hit, true, "the inner backdrop is the topmost hit target");
    for (const type of ["mousePressed", "mouseReleased"]) {
      await page.call("Input.dispatchMouseEvent", { type, x: point.x, y: point.y, button: "left", clickCount: 1 });
    }
    await waitLabels(["Outer dialog"]);
    assert.deepEqual(await js("window.__modal.getCounts()"), { outer: 0, inner: 1 }, "only the inner modal closes on its backdrop");

    // (e) The opener row is removed while the inner modal is open; closing it focuses the outer modal.
    await reset();
    await openOuter();
    await clickElement(page, '[data-testid="delete-row"]');
    await waitLabels(["Outer dialog", "Inner dialog"]);
    await js("window.__modal.hideDelete()");
    await until(() => js("!document.querySelector('[data-testid=\"delete-row\"]')"), "the opener row is unmounted");
    await pressEscape();
    await waitLabels(["Outer dialog"]);
    const focused = await until(() => js(`(() => {
      const outer = document.querySelector('[aria-label="Outer dialog"]');
      const active = document.activeElement;
      return !!outer && !!active && active !== document.body && outer.contains(active);
    })()`), "focus returns inside the outer modal");
    assert.equal(focused, true, "focus must not fall back to document.body");

    // Property-style stack depth: N=1..4 nested Dialogs close in strict LIFO order.
    await js("window.__stack.open(0)");
    await reset();
    for (const depth of [1, 2, 3, 4]) {
      const expected = Array.from({ length: depth }, (_, index) => `Stack ${index + 1}`);
      await js(`window.__stack.open(${depth})`);
      await waitLabels(expected);
      await delay(50);
      for (let remaining = depth; remaining > 0; remaining -= 1) {
        await pressEscape();
        await waitLabels(expected.slice(0, remaining - 1));
      }
      assert.deepEqual(
        await js("window.__stack.getClosed()"),
        Array.from({ length: depth }, (_, index) => `Stack ${depth - index}`),
        `depth ${depth} closes in strict LIFO order`,
      );
      await waitLabels([]);
    }

    await reset();
    assert.deepEqual(errors, [], "the modal interactions must not throw");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
      () => rm(entryDir, { recursive: true, force: true }),
    ], bodyError);
  }
});
