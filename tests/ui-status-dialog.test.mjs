import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { bundleHarness } from "./helpers/ssr.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";

const OUT_DIR = path.resolve(".test-cache/gov026-status-dialog");

const TONE_CLASS = {
  neutral: "text-ink-secondary",
  warm: "text-accent-warm",
  cool: "text-accent-cool",
  emerald: "text-accent-emerald",
  danger: "text-accent-rose",
};

function badgeTone(html) {
  const tones = Object.entries(TONE_CLASS)
    .filter(([, cls]) => html.includes(cls))
    .map(([tone]) => tone);
  assert.equal(tones.length, 1, `expected exactly one tone in ${html}`);
  return tones[0];
}

async function loadHarness() {
  return bundleHarness(OUT_DIR, "status-harness", [
    `export { statusTone } from "@/ui/status";`,
    `export { Badge, Dialog } from "@/ui/primitives";`,
    `export { DelegateCard } from "@/features/chat/DelegateCard";`,
    `export { WebUnlockScreen } from "@/features/auth/WebUnlockScreen";`,
  ]);
}

test("[GOV-026] shared lifecycle words map to one Badge tone everywhere", async () => {
  const mod = await loadHarness();
  const expected = {
    running: "cool",
    completed: "emerald",
    passed: "emerald",
    merged: "emerald",
    failed: "danger",
    cancelled: "neutral",
    queued: "warm",
    pending: "warm",
    awaiting_approval: "warm",
    may_still_be_running: "warm",
  };
  for (const [status, tone] of Object.entries(expected)) {
    assert.equal(mod.statusTone(status), tone, status);
    // A caller's domain extras never override a shared lifecycle word.
    assert.equal(mod.statusTone(status, { [status]: "danger", other: "warm" }), tone, status);
    const html = renderToStaticMarkup(
      React.createElement(mod.Badge, { variant: mod.statusTone(status) }, status),
    );
    assert.equal(badgeTone(html), tone, status);
  }
  assert.equal(mod.statusTone("conflict", { conflict: "warm" }), "warm");
  assert.equal(mod.statusTone("unverified"), "neutral");
  assert.equal(mod.statusTone("constructor"), "neutral");
});

test("[GOV-026] DelegateCard renders its status and verification badges through the shared tones", async () => {
  const mod = await loadHarness();
  const render = (status, verificationStatus) =>
    renderToStaticMarkup(
      React.createElement(mod.DelegateCard, {
        result: {
          id: "del-1",
          role: "builder",
          status,
          conclusion: "Conclusion text",
          evidence: [],
          reworkCount: 0,
          verificationStatus,
          verificationReason: null,
          rawText: "Conclusion text",
        },
        onPreviewArtifact: () => {},
      }),
    );
  const badges = (html) =>
    [...html.matchAll(/<span class="inline-flex items-center gap-1 rounded-\[5px\][^"]*"[^>]*>(.*?)<\/span>/g)].map(
      ([whole, text]) => ({ text: text.replace(/<[^>]+>/g, ""), tone: badgeTone(whole) }),
    );
  const cancelled = badges(render("cancelled", "pending"));
  assert.ok(cancelled.some((b) => b.text === "Cancelled" && b.tone === "neutral"), JSON.stringify(cancelled));
  assert.ok(cancelled.some((b) => b.text === "Verifying" && b.tone === "warm"), JSON.stringify(cancelled));
  const incomplete = badges(render("incomplete", "reworked_passed"));
  assert.ok(incomplete.some((b) => b.text === "Incomplete" && b.tone === "warm"), JSON.stringify(incomplete));
  assert.ok(incomplete.some((b) => b.tone === "emerald"), JSON.stringify(incomplete));
  const failed = badges(render("failed", "failed"));
  assert.ok(failed.filter((b) => b.tone === "danger").length >= 2, JSON.stringify(failed));
});

test("[GOV-026] the web unlock screen renders inside the shared modal Dialog", async () => {
  const mod = await loadHarness();
  const html = renderToStaticMarkup(
    React.createElement(mod.WebUnlockScreen, { open: true, onUnlocked: () => {} }),
  );
  assert.match(html, /role="dialog"/);
  assert.match(html, /aria-modal="true"/);
  assert.match(html, /aria-label="Unlock[^"]*"/);
  assert.match(html, /data-testid="web-unlock-screen"/);
  assert.equal(
    renderToStaticMarkup(React.createElement(mod.WebUnlockScreen, { open: false, onUnlocked: () => {} })),
    "",
  );
});

async function bundleBrowserHarness(dir) {
  // The entry lives inside the repo so react resolves from its node_modules.
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "dialog-entry.tsx");
  await writeFile(
    entry,
    [
      `import React, { useState } from "react";`,
      `import { createRoot } from "react-dom/client";`,
      `import { Dialog } from "@/ui/primitives";`,
      `const w = window as unknown as { closes: number; setDismissable: (d: boolean) => void };`,
      `w.closes = 0;`,
      `function Harness() {`,
      `  const [dismissable, setDismissable] = useState(false);`,
      `  w.setDismissable = setDismissable;`,
      `  return (`,
      `    <Dialog open ariaLabel="Harness dialog" onClose={dismissable ? () => { w.closes += 1; } : undefined}>`,
      `      <button type="button">Inside</button>`,
      `    </Dialog>`,
      `  );`,
      `}`,
      `createRoot(document.getElementById("root")!).render(<Harness />);`,
    ].join("\n"),
  );
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "DialogHarness", fileName: () => "dialog.js" },
    },
  });
  const html = path.join(dir, "dialog.html");
  // Minimal layout in place of the Tailwind build: a full-viewport backdrop with
  // the dialog away from the top-left corner that the test clicks.
  const css = "body{margin:0}.fixed{position:fixed}.inset-0{inset:0}[role=dialog]{margin:120px auto;width:300px}";
  await writeFile(html, `<!doctype html><style>${css}</style><body><div id="root"></div><script src="dialog.js"></script></body>`);
  return pathToFileURL(html).href;
}

test("[GOV-026] a Dialog without onClose ignores Escape and backdrop clicks in a real browser", { timeout: 90_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-dialog-"));
  let browser;
  try {
    const url = await bundleBrowserHarness(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const pageErrors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      pageErrors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    const until = async (expr, message) => {
      const by = Date.now() + 5000;
      while (!(await page.evaluate(expr).catch(() => false))) {
        assert.ok(Date.now() < by, message);
        await delay(25);
      }
    };
    await until(`!!document.querySelector('[role=dialog][aria-modal="true"]')`, "the dialog must mount");
    const press = async () => {
      await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, x: 5, y: 5, button: "left", clickCount: 1 });
      }
      await delay(50);
    };

    await press();
    assert.equal(await page.evaluate("window.closes"), 0, "Escape and backdrop must not dismiss a dialog without onClose");
    assert.equal(await page.evaluate(`!!document.querySelector('[role=dialog]')`), true);
    assert.deepEqual(pageErrors, [], "ignoring a dismiss attempt must not throw");

    await page.evaluate("window.setDismissable(true)");
    await delay(50);
    await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await delay(50);
    assert.equal(await page.evaluate("window.closes"), 1, "Escape dismisses a dialog with onClose");
    for (const type of ["mousePressed", "mouseReleased"]) {
      await page.call("Input.dispatchMouseEvent", { type, x: 5, y: 5, button: "left", clickCount: 1 });
    }
    await delay(50);
    assert.equal(await page.evaluate("window.closes"), 2, "a backdrop click dismisses a dialog with onClose");
  } finally {
    await browser?.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
