import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { bundleHarness } from "./helpers/ssr.mjs";

const OUT_DIR = path.resolve(".test-cache/card3-motion-smoothness");

async function loadUiHarness() {
  return bundleHarness(
    OUT_DIR,
    "motion-smoothness-harness",
    [
      `export { Button, Dialog, Meter } from "@/ui/primitives";`,
      `export { prefersReducedMotion, runAnimatedMountEffect } from "@/ui/motion";`,
      `export { SplitWorkspace } from "@/app/SplitWorkspace";`,
      `export { TopNav } from "@/app/TopNav";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
}

test("[Card 3.8] prefers-reduced-motion unmounts useAnimatedMount in 0ms without blocking pointer events for 240ms", async () => {
  const mod = await loadUiHarness();

  const prevWindow = globalThis.window;
  try {
    globalThis.window = {
      localStorage: { getItem: () => null, setItem: () => {} },
      matchMedia: (query) => ({
        matches: query === "(prefers-reduced-motion: reduce)",
        media: query,
      }),
    };
    assert.equal(mod.prefersReducedMotion(), true);

    // Closing under reduced motion MUST unmount synchronously (0ms, 0 timers)
    let mounted = true;
    let visible = true;
    let timeoutCalls = 0;
    const cleanupReduced = mod.runAnimatedMountEffect({
      open: false,
      exitMs: 240,
      reducedMotion: mod.prefersReducedMotion(),
      setMounted: (v) => {
        mounted = v;
      },
      setVisible: (v) => {
        visible = v;
      },
      scheduleTimeout: () => {
        timeoutCalls += 1;
        return 1;
      },
      cancelTimeout: () => {},
    });
    assert.equal(visible, false);
    assert.equal(mounted, false, "reduced motion must unmount in 0ms");
    assert.equal(timeoutCalls, 0, "reduced motion must not schedule a 240ms exit timer");
    cleanupReduced();

    // Opening under reduced motion immediately renders Dialog visible (no 2-rAF opacity-0 stall)
    const dialogHtml = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        null,
        React.createElement(
          mod.Dialog,
          { open: true, onClose: () => {}, ariaLabel: "Reduced Motion Dialog" },
          React.createElement("div", null, "Dialog body"),
        ),
      ),
    );
    assert.match(dialogHtml, /opacity-100/, "Dialog under reduced motion should be immediately visible");
    assert.doesNotMatch(
      dialogHtml,
      /opacity-0 pointer-events-none/,
      "Dialog under reduced motion must not block with opacity-0 pointer-events-none",
    );

    // Closing under normal motion schedules exact exitMs timer and unmounts when timer fires
    globalThis.window = {
      matchMedia: (query) => ({ matches: false, media: query }),
    };
    assert.equal(mod.prefersReducedMotion(), false);
    mounted = true;
    visible = true;
    let scheduledDelay = -1;
    let scheduledFn = null;
    const cleanupNormal = mod.runAnimatedMountEffect({
      open: false,
      exitMs: 240,
      reducedMotion: mod.prefersReducedMotion(),
      setMounted: (v) => {
        mounted = v;
      },
      setVisible: (v) => {
        visible = v;
      },
      scheduleTimeout: (fn, ms) => {
        scheduledDelay = ms;
        scheduledFn = fn;
        return 7;
      },
      cancelTimeout: () => {},
    });
    assert.equal(visible, false);
    assert.equal(mounted, true, "normal motion waits for exit animation before unmount");
    assert.equal(scheduledDelay, 240);
    scheduledFn();
    assert.equal(mounted, false);
    cleanupNormal();
  } finally {
    if (prevWindow === undefined) {
      delete globalThis.window;
    } else {
      globalThis.window = prevWindow;
    }
  }
});

test("[Card 3.8] SplitWorkspace avoids per-frame width transition and uses compositor transform + contain isolation", async () => {
  const mod = await loadUiHarness();

  const sharedProps = {
    isOverlay: false,
    widthPx: 460,
    isDragging: false,
    resolvedTheme: "dark",
    tab: "preview",
    onTabChange: () => {},
    onClose: () => {},
    spaces: [],
    activeSpaceId: null,
    onSelectSpace: () => {},
    onAllocateSpace: async () => {},
    onReleaseSpace: async () => {},
    onRunBrowserActions: async () => null,
    lastExecResult: null,
    artifact: null,
    pendingApprovals: [],
    onResolveApproval: () => {},
  };

  const openHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      null,
      React.createElement(mod.SplitWorkspace, { ...sharedProps, open: true }),
    ),
  );
  const closedHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      null,
      React.createElement(mod.SplitWorkspace, { ...sharedProps, open: false }),
    ),
  );

  assert.doesNotMatch(
    openHtml,
    /transition-\[width/,
    "wide-screen SplitWorkspace must never animate layout width per frame",
  );
  assert.match(
    openHtml,
    /transition-\[transform,opacity\]/,
    "wide-screen SplitWorkspace must animate compositor transform + opacity",
  );
  assert.match(
    openHtml,
    /contain:\s*layout style/,
    "wide-screen SplitWorkspace must isolate layout/style via CSS containment",
  );
  assert.match(openHtml, /translate-x-0/);
  assert.match(closedHtml, /translate-x-full/);
});

test("[Card 3.8] Button & TopNav eliminate transition-all and use unified --dur-* tokens; index.css restores .shimmer-text under reduced motion", async () => {
  const mod = await loadUiHarness();

  const buttonHtml = renderToStaticMarkup(
    React.createElement(mod.Button, { variant: "default" }, "Click"),
  );
  assert.doesNotMatch(buttonHtml, /\btransition-all\b/, "Button must not use transition-all");
  assert.match(
    buttonHtml,
    /transition-\[background-color,border-color,color,opacity,transform\]/,
    "Button must use explicit transition property list",
  );
  assert.match(buttonHtml, /\bduration-fast\b/);

  const topNavHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      null,
      React.createElement(mod.TopNav, {
        sidebarOpen: true,
        onToggleSidebar: () => {},
        activeModel: null,
        modelPaletteOpen: false,
        onToggleModelPalette: () => {},
        budget: null,
        hasMessages: true,
        budgetOpen: false,
        onToggleBudgetDrawer: () => {},
        activeSshProfile: null,
        sshOpen: false,
        onToggleSshDrawer: () => {},
        splitOpen: false,
        splitTab: "preview",
        hasReadyArtifact: false,
        onToggleSplit: () => {},
        config: null,
        settingsOpen: false,
        onToggleSettings: () => {},
        resolvedTheme: "dark",
        onToggleQuickTheme: () => {},
        pendingApprovalCount: 0,
        gatewayConnected: false,
      }),
    ),
  );
  assert.doesNotMatch(topNavHtml, /\btransition-all\b/, "TopNav must not use transition-all");

  const css = await readFile(path.resolve("src/index.css"), "utf8");
  assert.match(css, /--dur-instant:/);
  assert.match(css, /--dur-fast:/);
  assert.match(css, /--dur-base:/);
  assert.match(css, /--dur-panel:/);
  const reducedSectionIdx = css.indexOf("@media (prefers-reduced-motion: reduce)");
  assert.ok(reducedSectionIdx >= 0, "index.css must declare prefers-reduced-motion media query");
  const reducedSection = css.slice(reducedSectionIdx);
  assert.match(reducedSection, /\.shimmer-text\s*\{/);
  assert.match(reducedSection, /color:\s*var\(--text-secondary\)/);
  assert.match(reducedSection, /background:\s*none/);
  assert.match(reducedSection, /-webkit-text-fill-color:\s*currentColor/);
});

test("[GOV-016] the built stylesheet maps every transition duration onto the --dur-* scale", async () => {
  // Run the real Tailwind build over the real app sources with the real config.
  const result = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(
    "@tailwind utilities;",
    { from: undefined },
  );
  const css = result.css;
  for (const token of ["fast", "base", "panel"]) {
    const rule = new RegExp(`\\.duration-${token}\\s*\\{\\s*transition-duration:\\s*var\\(--dur-${token}\\)`);
    assert.match(css, rule, `duration-${token} must resolve to var(--dur-${token})`);
  }
  const durations = [...css.matchAll(/transition-duration:\s*([^;}]+)/g)].map((m) => m[1].trim());
  assert.ok(durations.length > 0, "the app must generate transition-duration utilities");
  const offScale = durations.filter((value) => !/^var\(--dur-(fast|base|panel)\)$/.test(value));
  assert.deepEqual(offScale, [], "no generated utility may hard-code a duration outside the --dur-* scale");
});

test("[MOTION-01] every animation and transition in the built app stylesheet runs on a --dur-* token", async () => {
  // Build the real stylesheet (src/index.css + every utility the app sources use) with the real config.
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const result = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  const literal = /^-?\d*\.?\d+m?s$/;
  const offScale = [];
  let animations = 0;
  result.root.walkDecls(/^(animation|animation-duration|transition|transition-duration)$/, (decl) => {
    // The reduced-motion block deliberately collapses every duration to 0.01ms.
    for (let node = decl.parent; node; node = node.parent) {
      if (node.type === "atrule" && /prefers-reduced-motion/.test(node.params)) return;
    }
    if (decl.prop.startsWith("animation")) animations += 1;
    const tokens = decl.value.split(/\s+/);
    const literals = tokens.filter((token) => literal.test(token));
    const onScale = tokens.some((token) => /^var\(--dur-[a-z]+\)$/.test(token));
    if (literals.length > 0 || (decl.value !== "none" && !onScale)) {
      offScale.push(`${decl.parent.selector ?? decl.parent.name}: ${decl.prop}: ${decl.value}`);
    }
  });
  assert.ok(animations >= 5, "the app must generate its keyframe animations");
  assert.deepEqual(offScale, [], "no animation or transition may hard-code a duration outside the --dur-* scale");
});

test("[MOTION-01] Meter moves progress fills with compositor transforms and stacks segments without overflow", async () => {
  const mod = await loadUiHarness();
  const html = renderToStaticMarkup(
    React.createElement(mod.Meter, {
      className: "h-2",
      segments: [
        { pct: 70, className: "bg-accent-cool" },
        { pct: 50, className: "bg-accent-rose" },
      ],
    }),
  );
  assert.doesNotMatch(html, /\btransition-all\b/);
  assert.doesNotMatch(html, /width:\s*\d/, "progress must not animate layout width");
  assert.match(html, /transition-transform/);
  const fills = [...html.matchAll(/data-meter-pct="([\d.]+)"[^>]*style="transform:([^"]+)"/g)].map((m) => [
    Number(m[1]),
    m[2].trim(),
  ]);
  assert.deepEqual(fills, [
    [70, "translateX(0%) scaleX(0.7)"],
    [30, "translateX(70%) scaleX(0.3)"],
  ], "the second segment starts where the first ends and is capped at the track's remaining 30%");
});
