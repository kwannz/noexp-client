// MOTION-01: presence motion in a real browser. The page loads the real Drawer, Dialog
// and approval components with the stylesheet built from the real src/index.css and
// Tailwind config, and is driven with real input events over the DevTools protocol.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { build } from "vite";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";

const OUT_DIR = path.resolve(".test-cache/motion-presence-browser");

const HARNESS = `
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { Drawer, DrawerBackdrop } from "@/ui/primitives";
import { AskBanner } from "@/features/ask/AskBanner";
import { MessageQueueBar } from "@/features/chat/MessageQueueBar";
import { ErrorToast, type ToastMessage } from "@/app/ErrorToast";
import { Presence } from "@/ui/motion";
import type { AskRequest, MessageQueueSnapshot, QueuedMessage } from "@/core/bindings";

const w = window as unknown as Record<string, unknown> & { behindClicks: number; resolved: Array<{ id: string; at: number }> };
w.behindClicks = 0;
w.resolved = [];

function ask(id: string, summary: string): AskRequest {
  return {
    requestId: id, conversationId: "c1", spaceId: null, kind: "guard_action", category: "external_submit",
    summary, whyAsked: "", mergedItems: [], targetUrl: null, actionsPreview: [], createdAt: "2026-12-02T00:00:00Z",
  };
}
w.ask = ask;
w.queued = (id: string, content: string): QueuedMessage => ({
  id, conversationId: "c1", content, attachments: [], status: "pending",
  createdAt: "2026-12-02T00:00:00Z", updatedAt: "2026-12-02T00:00:00Z",
});
w.toast = (id: number, text: string): ToastMessage => ({ id, kind: "info", text });

function Harness() {
  const [open, setOpen] = useState(false);
  const [approvals, setApprovals] = useState<AskRequest[]>([]);
  w.setApprovals = setApprovals;
  const [queue, setQueue] = useState<MessageQueueSnapshot | null>(null);
  w.setQueue = (items: QueuedMessage[] | null) =>
    setQueue(items && { conversationId: "c1", paused: false, items });
  const [toast, setToast] = useState<ToastMessage | null>(null);
  w.setToast = setToast;
  const [plan, setPlan] = useState<string | null>(null);
  w.setPlan = setPlan;
  const settle = async () => undefined;
  return (
    <I18nProvider>
      <button id="trigger" type="button" onClick={() => setOpen(true)}>Open drawer</button>
      <button id="behind" type="button" style={{ position: "fixed", right: 60, top: 320 }}
        onClick={() => { w.behindClicks += 1; }}>Behind</button>
      <DrawerBackdrop open={open} onClose={() => setOpen(false)} />
      <Drawer open={open} onClose={() => setOpen(false)} title="Harness drawer">
        <button id="inside" type="button">Inside</button>
      </Drawer>
      <AskBanner floating approvals={approvals} onResolve={(id) => {
        w.resolved.push({ id, at: performance.now() });
        setApprovals((list) => list.filter((item) => item.requestId !== id));
      }} />
      <div style={{ position: "fixed", left: 20, bottom: 20, width: 420 }}>
        <MessageQueueBar queue={queue} isStreaming={false} onUpdate={settle} onDelete={settle}
          onInjectNow={settle} onResume={settle} onClear={settle} />
        <Presence testId="plan-slot">{plan && <p id="plan">{plan}</p>}</Presence>
      </div>
      <ErrorToast toast={toast} onDismiss={() => setToast(null)} onInspectRun={() => undefined} />
    </I18nProvider>
  );
}
createRoot(document.getElementById("root")!).render(<Harness />);
`;

async function buildPage(dir) {
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "presence-entry.tsx");
  await writeFile(entry, HARNESS);
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "PresenceHarness", fileName: () => "presence.js" },
    },
  });
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const css = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  await writeFile(path.join(dir, "presence.css"), css.css);
  const html = path.join(dir, "presence.html");
  await writeFile(
    html,
    `<!doctype html><html class="light"><head><link rel="stylesheet" href="presence.css"></head>` +
      `<body><div id="root"></div><script src="presence.js"></script></body></html>`,
  );
  return pathToFileURL(html).href;
}

async function withPage(t, run) {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-motion-"));
  let browser;
  try {
    const url = await buildPage(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    const until = async (expr, message, ms = 3000) => {
      const by = Date.now() + ms;
      while (!(await page.evaluate(expr))) {
        assert.ok(Date.now() < by, message);
        await delay(10);
      }
    };
    const click = async (selector) => {
      const box = await page.evaluate(
        `(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`,
      );
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, x: box.x, y: box.y, button: "left", clickCount: 1 });
      }
    };
    const escape = async () => {
      await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    };
    const reducedMotion = (on) =>
      page.call("Emulation.setEmulatedMedia", {
        features: [{ name: "prefers-reduced-motion", value: on ? "reduce" : "no-preference" }],
      });
    await until(`!!document.getElementById("trigger")`, "the harness must render");
    await run({ page, until, click, escape, reducedMotion });
    assert.deepEqual(errors, [], "the page must not throw");
  } finally {
    await browser?.stop();
    await rm(dir, { recursive: true, force: true });
  }
}

const DRAWER = `document.querySelector('[role=dialog][aria-label="Harness drawer"]')`;
const drawerShown = `(() => { const d = ${DRAWER}; return !!d && !d.hasAttribute("inert") && new DOMMatrix(getComputedStyle(d).transform).m41 === 0; })()`;

test("[MOTION-01] closing a drawer returns focus to its trigger at once, 20 times in a row, while the exit plays", { timeout: 120_000 }, async (t) => {
  await withPage(t, async ({ page, until, click, escape }) => {
    await reducedMotionOff(page);
    for (let i = 0; i < 20; i += 1) {
      await click("#trigger");
      await until(`document.activeElement && ${DRAWER}?.contains(document.activeElement)`, `cycle ${i}: focus moves into the drawer`);
      await until(drawerShown, `cycle ${i}: the drawer slides fully in`);
      await escape();
      const started = Date.now();
      await until(`document.activeElement?.id === "trigger"`, `cycle ${i}: focus returns to the trigger`, 150);
      assert.equal(
        await page.evaluate(`${DRAWER}?.hasAttribute("inert") === true`),
        true,
        `cycle ${i}: focus is back before the exit finishes, and the exiting drawer is inert`,
      );
      await until(`!${DRAWER}`, `cycle ${i}: the drawer unmounts after its exit`, 2000);
      assert.ok(Date.now() - started >= 150, `cycle ${i}: the exit runs on --dur-panel rather than vanishing`);
    }
  });
});

test("[MOTION-01] reopening during the exit reverses it, and the uncovered page takes clicks during the exit", { timeout: 120_000 }, async (t) => {
  await withPage(t, async ({ page, until, click, escape }) => {
    await reducedMotionOff(page);
    await click("#trigger");
    await until(drawerShown, "the drawer slides in");
    await escape();
    await delay(60);
    assert.equal(await page.evaluate(`!!${DRAWER}`), true, "the drawer is still exiting");
    // The trigger sits under the exiting backdrop; the backdrop no longer takes input.
    await click("#trigger");
    await delay(400);
    assert.equal(await page.evaluate(drawerShown), true, "reopening mid-exit keeps the drawer and slides it back in");

    await escape();
    await delay(30);
    // #behind is under the drawer panel; it must take the click while the panel slides away.
    await click("#behind");
    assert.equal(await page.evaluate("window.behindClicks"), 1, "the click lands without waiting for the exit");
    assert.equal(await page.evaluate(`!!${DRAWER}`), true, "the click happened during the exit");
  });
});

test("[MOTION-01] an OS reduced-motion change while the drawer is open or closing applies at once", { timeout: 120_000 }, async (t) => {
  await withPage(t, async ({ page, until, click, escape, reducedMotion }) => {
    await reducedMotion(false);
    await click("#trigger");
    await until(drawerShown, "the drawer slides in");
    await reducedMotion(true);
    await until(`matchMedia("(prefers-reduced-motion: reduce)").matches`, "the emulated OS setting applies");
    await escape();
    await until(`!${DRAWER}`, "with reduced motion the drawer closes without an exit animation", 100);

    await reducedMotion(false);
    await click("#trigger");
    await until(drawerShown, "the drawer slides in again");
    await escape();
    await delay(50);
    assert.equal(await page.evaluate(`!!${DRAWER}`), true, "turning reduced motion off restores the exit");
    // Switching reduced motion on in the middle of that exit ends it at once.
    await reducedMotion(true);
    await until(`!${DRAWER}`, "a reduced-motion change mid-exit unmounts the drawer immediately", 60);
  });
});

const BANNER = `document.querySelector('[role=alertdialog]')`;
const approveOnce = `[...document.querySelectorAll('[role=alertdialog] button')].find((b) => b.textContent.includes("Approve once"))`;

test("[MOTION-01] an answered approval exits without delaying the answer, and a new request interrupts the exit", { timeout: 120_000 }, async (t) => {
  await withPage(t, async ({ page, until }) => {
    await reducedMotionOff(page);
    const clickApprove = async () => {
      const box = await page.evaluate(
        `(() => { const r = ${approveOnce}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`,
      );
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, x: box.x, y: box.y, button: "left", clickCount: 1 });
      }
    };
    await page.evaluate(`window.setApprovals([window.ask("a1", "Submit the first form")])`);
    await until(`${BANNER}?.textContent.includes("Submit the first form")`, "the approval appears");
    await delay(300);

    await clickApprove();
    assert.deepEqual(
      await page.evaluate("window.resolved.map((r) => r.id)"),
      ["a1"],
      "the answer is sent on the click, not after the exit",
    );
    assert.equal(
      await page.evaluate(`${BANNER}?.hasAttribute("inert") === true && ${BANNER}.textContent.includes("Submit the first form")`),
      true,
      "the answered card stays on screen, inert, while it exits",
    );
    await clickApprove();
    assert.equal(await page.evaluate("window.resolved.length"), 1, "an exiting card cannot be answered twice");

    await page.evaluate(`window.setApprovals([window.ask("a2", "Send the second message")])`);
    await until(
      `${BANNER} && !${BANNER}.hasAttribute("inert") && ${BANNER}.textContent.includes("Send the second message")`,
      "a new request replaces the exiting card at once",
      200,
    );
    await delay(400);
    assert.equal(await page.evaluate(`!!${BANNER} && !${BANNER}.hasAttribute("inert")`), true, "the new request stays");

    await clickApprove();
    assert.deepEqual(await page.evaluate("window.resolved.map((r) => r.id)"), ["a1", "a2"]);
    assert.equal(await page.evaluate(`!!${BANNER}`), true, "the card plays its exit");
    await until(`!${BANNER}`, "the card unmounts after the exit", 2000);
  });
});

const ROWS = `[...document.querySelectorAll('[data-testid=queued-message-item]')].map((r) => ({ text: r.textContent, exiting: r.hasAttribute("inert") }))`;

test("[MOTION-01] sent queue items, run feedback and plan slots play an exit and yield to new content", { timeout: 120_000 }, async (t) => {
  await withPage(t, async ({ page, until, reducedMotion }) => {
    await reducedMotion(false);

    // Message queue: a dispatched item leaves in place while the rest stay live.
    await page.evaluate(`window.setQueue([window.queued("q1", "first queued"), window.queued("q2", "second queued")])`);
    await until(`document.querySelectorAll('[data-testid=queued-message-item]').length === 2`, "both queued items show");
    await page.evaluate(`window.setQueue([window.queued("q2", "second queued")])`);
    await until(`${ROWS}.length === 2`, "the sent item is still rendered", 100);
    const rows = await page.evaluate(ROWS);
    assert.deepEqual(rows.map((r) => [r.text.includes("first queued"), r.exiting]), [[true, true], [false, false]],
      "the sent item exits from its own position, inert; the remaining item stays live");
    await until(`${ROWS}.length === 1`, "the sent item unmounts after its exit", 2000);
    await page.evaluate("window.setQueue(null)");
    await until(`document.querySelector('[data-testid=message-queue-bar]')?.hasAttribute("inert")`, "the emptied queue bar exits as a whole", 100);
    await until(`!document.querySelector('[data-testid=message-queue-bar]')`, "and then unmounts", 2000);

    // Run feedback toast: dismissing plays the exit; the next message replaces it at once.
    await page.evaluate(`window.setToast(window.toast(1, "Run finished"))`);
    await until(`document.querySelector('[role=status]')?.textContent.includes("Run finished")`, "the toast shows");
    await page.evaluate("window.setToast(null)");
    await delay(30);
    assert.equal(await page.evaluate(`!!document.querySelector('[role=status]')?.textContent.includes("Run finished")`), true,
      "the dismissed toast is still exiting");
    await page.evaluate(`window.setToast(window.toast(2, "Run cancelled"))`);
    await until(`document.querySelector('[role=status]')?.textContent.includes("Run cancelled")`, "a new toast interrupts the exit", 100);
    await reducedMotion(true);
    await page.evaluate("window.setToast(null)");
    await until(`!document.querySelector('[role=status]')`, "with reduced motion the toast leaves at once", 60);
    await reducedMotion(false);

    // Plan approval slot.
    await page.evaluate(`window.setPlan("Plan A")`);
    await until(`!!document.getElementById("plan")`, "the plan slot shows");
    await page.evaluate("window.setPlan(null)");
    await delay(30);
    assert.equal(await page.evaluate(`document.querySelector('[data-testid=plan-slot]')?.hasAttribute("inert") === true`), true,
      "the approved plan exits, inert");
    await page.evaluate(`window.setPlan("Plan B")`);
    await until(`document.getElementById("plan")?.textContent === "Plan B" && !document.querySelector('[data-testid=plan-slot]').hasAttribute("inert")`,
      "a new plan replaces the exiting one at once", 100);
    await page.evaluate("window.setPlan(null)");
    await until(`!document.querySelector('[data-testid=plan-slot]')`, "the slot unmounts after its exit", 2000);
  });
});

async function reducedMotionOff(page) {
  await page.call("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "no-preference" }],
  });
}
