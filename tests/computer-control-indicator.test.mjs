import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("computer-control");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

const start = (action, app) => ({ runId: "r1", conversationId: "c1", active: true, action, app });
const end = (action, app) => ({ runId: "r1", conversationId: "c1", active: false, action, app });

test("[M7-01] the desktop indicator stays up from an operation's start until its end or cancellation", async () => {
  const mod = await loadTsModule("src/features/computer/computerControlState.ts", "computerControlState.mjs");
  let state = mod.IDLE_COMPUTER_CONTROL;
  assert.equal(state.current, null);

  state = mod.applyComputerControlEvent(state, start("click", "Calculator"));
  assert.equal(state.current.app, "Calculator");
  // A queued operation starts while the first is still running.
  state = mod.applyComputerControlEvent(state, start("screenshot", "Notes"));
  assert.equal(state.active, 2);
  assert.equal(state.current.app, "Notes");
  // The first one ends: still operating.
  state = mod.applyComputerControlEvent(state, end("click", "Calculator"));
  assert.equal(state.active, 1);
  assert.notEqual(state.current, null);
  // Cancellation ends the last one: the indicator disappears.
  state = mod.applyComputerControlEvent(state, end("screenshot", "Notes"));
  assert.deepEqual(state, { active: 0, current: null });
});

test("[M7-01] the indicator names the app and action and offers the stop control and shortcut", async () => {
  const [mod, i18n] = await Promise.all([
    loadTsModule("src/features/computer/ComputerControlIndicator.tsx", "ComputerControlIndicator.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-computer.mjs"),
  ]);
  let stops = 0;
  const html = renderToStaticMarkup(
    React.createElement(mod.ComputerControlBanner, {
      current: start("click", "Calculator"),
      stopping: false,
      error: null,
      onStop: () => { stops += 1; },
    }),
  );
  assert.match(html, /role="status"/);
  assert.match(html, /noexp is operating Calculator \(click\)/);
  assert.match(html, />Stop</);
  assert.match(html, /Ctrl\+Alt\+Shift\+Esc/);
  assert.match(html, /motion-safe:animate-pulse/, "the pulse honours reduced motion");
  assert.equal(stops, 0);

  // Idle: nothing is rendered (no event has arrived).
  assert.equal(renderToStaticMarkup(React.createElement(mod.ComputerControlIndicator)), "");

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = i18n.createTranslator(locale);
    for (const key of ["computer.controlActive", "computer.controlActiveApp", "computer.controlStop", "computer.controlStopShortcut"]) {
      assert.notEqual(t(key), key, `${locale} ${key}`);
    }
  }
});
