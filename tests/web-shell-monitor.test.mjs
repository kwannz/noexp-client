import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-goal-p1-ui");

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

test("[Goal-1B] CI workflow runs three-platform Rust locked matrix without conflicting Ubuntu apt packages", async () => {
  const ciYaml = await readFile(
    path.join(rootDir, ".github/workflows/ci.yml"),
    "utf8",
  );
  assert.match(ciYaml, /ubuntu-22\.04/);
  assert.match(ciYaml, /macos-latest/);
  assert.match(ciYaml, /windows-latest/);
  assert.match(ciYaml, /libayatana-appindicator3-dev/);
  assert.doesNotMatch(
    ciYaml,
    /\blibappindicator3-dev\b/,
    "ci.yml must not install conflicting libappindicator3-dev",
  );
  assert.match(ciYaml, /cargo check --workspace --locked/);
  assert.match(ciYaml, /node scripts\/test-rust\.mjs/);
});

test("[Goal-1B] httpShell preserves structured AppErrorPayload fields, emits 401 authRequired + exchangeAccessCode unlock, and triggers onTransportResync on system:lagged and reconnect", async () => {
  const { createHttpShellClient, HttpShellAppError } = await loadTsModule(
    "src/core/transport/httpShell.ts",
    "httpShell.mjs",
  );

  // 1. Structured AppErrorPayload on non-2xx command + 401 authRequired + manual access code unlock
  let unlocked = false;
  const authNotices = [];
  const fetchMock = async (url, init) => {
    const u = String(url);
    if (u.endsWith("/api/auth/session")) {
      if (!unlocked) {
        return new Response(
          JSON.stringify({
            code: "SRV-401",
            class: "user_fixable",
            message: "Session cookie required",
            detail: "Missing HttpOnly session cookie",
            causes: ["no cookie"],
            sourceFile: "crates/server/src/auth.rs",
            sourceLine: 88,
            modulePath: "server::auth",
          }),
          { status: 401, headers: { "Content-Type": "application/json" } },
        );
      }
      return new Response(JSON.stringify({ csrfToken: "csrf-ok" }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    if (u.endsWith("/api/auth/exchange")) {
      const body = JSON.parse(String(init?.body ?? "{}"));
      if (body.token === "terminal-secret-code") {
        unlocked = true;
        return new Response(JSON.stringify({ csrfToken: "csrf-unlocked" }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      return new Response(
        JSON.stringify({
          code: "SRV-401",
          class: "user_fixable",
          message: "Invalid access code",
          detail: "Token rejected",
          causes: [],
        }),
        { status: 401, headers: { "Content-Type": "application/json" } },
      );
    }
    if (u.endsWith("/api/command")) {
      return new Response(
        JSON.stringify({
          code: "STO-042",
          class: "bug",
          message: "SQLite constraint failed",
          detail: "UNIQUE constraint failed: feedback_reports.id",
          causes: ["duplicate primary key"],
          runId: "run-999",
          sourceFile: "crates/store/src/stage8_state.rs",
          sourceLine: 142,
          modulePath: "store::stage8_state",
        }),
        { status: 500, headers: { "Content-Type": "application/json" } },
      );
    }
    return new Response("not found", { status: 404 });
  };

  const client = createHttpShellClient({
    baseUrl: "http://127.0.0.1:3210",
    fetchImpl: fetchMock,
    getLocationHref: () => "http://127.0.0.1:3210/",
    useGlobalBus: false,
    onAuthRequired: (n) => authNotices.push(n),
  });

  // Unauthenticated command triggers authRequired
  await assert.rejects(
    () => client.sendCommand({ cmd: "get_config" }),
    (err) => {
      assert.ok(err instanceof Error);
      assert.ok(err instanceof HttpShellAppError);
      assert.equal(err.code, "SRV-401");
      assert.equal(err.sourceFile, "crates/server/src/auth.rs");
      assert.equal(err.sourceLine, 88);
      assert.equal(err.modulePath, "server::auth");
      return true;
    },
  );
  assert.equal(authNotices.length, 1);
  assert.equal(authNotices[0].status, 401);

  // Unlock with access code succeeds
  const csrf = await client.exchangeAccessCode("terminal-secret-code");
  assert.equal(csrf, "csrf-unlocked");

  // Command returning structured 500 AppErrorPayload preserves all #[track_caller] fields
  await assert.rejects(
    () => client.sendCommand({ cmd: "get_config" }),
    (err) => {
      assert.ok(err instanceof Error);
      assert.equal(err.code, "STO-042");
      assert.equal(err.class, "bug");
      assert.equal(err.runId, "run-999");
      assert.equal(err.sourceFile, "crates/store/src/stage8_state.rs");
      assert.equal(err.sourceLine, 142);
      assert.equal(err.modulePath, "store::stage8_state");
      assert.deepEqual(err.causes, ["duplicate primary key"]);
      return true;
    },
  );

  // 2. SSE system:lagged + reconnect triggers onTransportResync
  const resyncReasons = [];
  const receivedPhases = [];
  let sseAttempt = 0;

  const encoder = new TextEncoder();
  const makeStream = (chunks) =>
    new ReadableStream({
      start(controller) {
        for (const c of chunks) {
          controller.enqueue(encoder.encode(c));
        }
        controller.close();
      },
    });

  const sseClient = createHttpShellClient({
    baseUrl: "http://127.0.0.1:3210",
    getLocationHref: () => "http://127.0.0.1:3210/",
    useGlobalBus: false,
    onTransportResync: (reason) => resyncReasons.push(reason),
    fetchImpl: async (url) => {
      const u = String(url);
      if (u.endsWith("/api/auth/session")) {
        return new Response(JSON.stringify({ csrfToken: "csrf-sse" }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (u.endsWith("/api/events")) {
        sseAttempt += 1;
        if (sseAttempt === 1) {
          return new Response(
            makeStream([
              'data: {"event":"system:lagged","payload":{"skipped":5}}\n\n',
              'data: {"event":"run:phase","payload":{"runId":"r1","phase":"calling"}}\n\n',
            ]),
            { status: 200, headers: { "Content-Type": "text/event-stream" } },
          );
        }
        return new Response(
          makeStream([
            'data: {"event":"run:phase","payload":{"runId":"r1","phase":"completed"}}\n\n',
          ]),
          { status: 200, headers: { "Content-Type": "text/event-stream" } },
        );
      }
      return new Response("not found", { status: 404 });
    },
  });

  const unlisten = await sseClient.listen("run:phase", (payload) => {
    receivedPhases.push(payload.phase);
  });

  // Wait briefly for initial stream EOF + 500ms reconnect
  await new Promise((r) => setTimeout(r, 750));
  unlisten();

  assert.ok(
    resyncReasons.some((r) => r.kind === "lagged" && r.skipped === 5),
    `Expected lagged resync event, got ${JSON.stringify(resyncReasons)}`,
  );
  assert.ok(
    resyncReasons.some((r) => r.kind === "reconnected" && r.attempt >= 1),
    `Expected reconnected resync event, got ${JSON.stringify(resyncReasons)}`,
  );
  assert.ok(receivedPhases.includes("calling"));
  assert.ok(receivedPhases.includes("completed"));
});

test("[Goal-1B] useGlobalShortcuts Escape stack covers all drawers via unified activeDrawer and preserves top-most priority", async () => {
  const { resolveTopEscapeSurface } = await loadTsModule(
    "src/app/useGlobalShortcuts.ts",
    "useGlobalShortcuts.mjs",
  );

  const base = {
    modelPaletteOpen: false,
    activeDrawer: null,
    isCompactViewport: false,
    splitOpen: false,
    sidebarOpen: false,
  };

  assert.equal(resolveTopEscapeSurface(base), null);
  for (const drawerId of [
    "diagnostics",
    "memory",
    "plugins",
    "rules",
    "roles",
    "skills",
    "tasks",
    "workspace",
    "settings",
    "ssh",
    "budget",
  ]) {
    assert.equal(
      resolveTopEscapeSurface({ ...base, activeDrawer: drawerId }),
      drawerId,
    );
  }
  assert.equal(
    resolveTopEscapeSurface({
      ...base,
      modelPaletteOpen: true,
      activeDrawer: "diagnostics",
    }),
    "modelPalette",
  );
  assert.equal(
    resolveTopEscapeSurface({
      ...base,
      isCompactViewport: true,
      splitOpen: true,
      sidebarOpen: true,
    }),
    "compactSplit",
  );
  assert.equal(
    resolveTopEscapeSurface({
      ...base,
      isCompactViewport: true,
      sidebarOpen: true,
    }),
    "compactSidebar",
  );
});

test("[Goal-1B] Feedback redacted diagnostics preview, Monitor KPIs & hotspot formatting, i18n parity, IME guard, Rule 4 isolation, and 8/8 ENFORCED gates", async () => {
  const [fbMod, monMod, enMod, zhCnMod, zhTwMod] = await Promise.all([
    loadTsModule("src/features/feedback/store.ts", "feedbackStore.mjs"),
    loadTsModule("src/features/monitor/store.ts", "monitorStore.mjs"),
    loadTsModule("src/core/i18n/locales/enExt.ts", "enExt.mjs"),
    loadTsModule("src/core/i18n/locales/zhCNExt.ts", "zhCNExt.mjs"),
    loadTsModule("src/core/i18n/locales/zhTWExt.ts", "zhTWExt.mjs"),
  ]);

  // Feedback helpers
  assert.equal(
    fbMod.formatErrorSourceLocation("crates/net/src/http.rs", 214),
    "crates/net/src/http.rs:214",
  );
  assert.equal(fbMod.normalizeFeedbackTag("  Web Auth! "), "web-auth");
  const preview = JSON.parse(
    fbMod.buildRedactedDiagnosticPreview({
      ...fbMod.createEmptyFeedbackDraft("conv-1"),
      errorCode: "NET-031",
      sourceFile: "crates/net/src/http.rs",
      sourceLine: 214,
      modulePath: "net::http",
      runId: "run-55",
      tags: ["net"],
    }),
  );
  assert.equal(preview.errorCode, "NET-031");
  assert.equal(preview.sourceLocation, "crates/net/src/http.rs:214");
  assert.equal(preview.privacy.includesMessageBodies, false);
  assert.equal(preview.privacy.includesSecrets, false);

  // Monitor KPIs & hotspot location formatting
  const kpis = monMod.computeMonitorKpis({
    totalRuns: 20,
    failedRuns: 3,
    openFeedback: 2,
    totalTokens: 125000,
    avgRunMs: 1850,
    hotspots: [],
    buckets: [],
    recentFeedback: [],
    generatedAt: "2026-12-01T06:50:00Z",
  });
  assert.equal(kpis.succeededRuns, 17);
  assert.equal(kpis.successRatePct, 85);
  assert.equal(
    monMod.formatHotspotLocation({
      sourceFile: "crates/core/src/run/runner.rs",
      sourceLine: 412,
      modulePath: "core::run::runner",
    }),
    "crates/core/src/run/runner.rs:412",
  );
  assert.deepEqual(
    monMod.computeBucketScale([
      { label: "10:00", runCount: 4, errorCount: 1, totalTokens: 500, avgDurationMs: 400 },
      { label: "11:00", runCount: 12, errorCount: 3, totalTokens: 2000, avgDurationMs: 600 },
    ]),
    { maxRuns: 12, maxErrors: 3 },
  );

  // Trilingual parity & zero forbidden terms (merged into locales/*Ext.ts; temp goalP1Keys.ts deleted)
  const dicts = {
    en: enMod.enExt,
    "zh-CN": zhCnMod.zhCNExt,
    "zh-TW": zhTwMod.zhTWExt,
  };
  const enKeys = Object.keys(dicts.en).sort();
  assert.ok(enKeys.length >= 60);
  assert.deepEqual(Object.keys(dicts["zh-CN"]).sort(), enKeys);
  assert.deepEqual(Object.keys(dicts["zh-TW"]).sort(), enKeys);

  const { existsSync } = await import("node:fs");
  assert.equal(
    existsSync(path.join(rootDir, "src/core/i18n/locales/goalP1Keys.ts")),
    false,
    "temporary goalP1Keys.ts must be deleted after merging into locales/*Ext.ts",
  );

  const forbidden = /\b(harness|HITL|offload|Prism|RAG|rolling summary)\b/i;
  for (const loc of ["en", "zh-CN", "zh-TW"]) {
    for (const [k, v] of Object.entries(dicts[loc])) {
      assert.doesNotMatch(
        v,
        forbidden,
        `Forbidden term in ${loc}Ext[${k}]: ${v}`,
      );
    }
  }

  // Runtime rendering of WebUnlockScreen, FeedbackDrawer, MonitorDrawer + zero remote telemetry state (Card 2 #6)
  const [authCompMod, fbCompMod, monCompMod, monStoreCompMod] = await Promise.all([
    loadTsModule("src/features/auth/WebUnlockScreen.tsx", "webUnlock-wsm.mjs"),
    loadTsModule("src/features/feedback/FeedbackDrawer.tsx", "feedbackDrawer-wsm.mjs"),
    loadTsModule("src/features/monitor/MonitorDrawer.tsx", "monitorDrawer-wsm.mjs"),
    loadTsModule("src/features/monitor/store.ts", "monitorStore-wsm.mjs"),
  ]);
  const unlockHtml = renderToStaticMarkup(
    React.createElement(authCompMod.WebUnlockScreen, {
      open: true,
      onUnlocked: () => {},
    }),
  );
  assert.ok(unlockHtml.length > 0, "WebUnlockScreen must render when open");
  const fbHtml = renderToStaticMarkup(
    React.createElement(fbCompMod.FeedbackDrawer, { open: true, onClose: () => {} }),
  );
  assert.ok(fbHtml.length > 0, "FeedbackDrawer must render when open");
  const monHtml = renderToStaticMarkup(
    React.createElement(monCompMod.MonitorDrawer, { open: true, onClose: () => {} }),
  );
  assert.doesNotMatch(
    monHtml,
    /telemetry/i,
    "MonitorDrawer rendered UI must not contain removed remote telemetry controls",
  );
  const monStateKeys = Object.keys(monStoreCompMod.useMonitorStore.getState()).filter(
    (k) => /telemetry/i.test(k),
  );
  assert.deepEqual(
    monStateKeys,
    [],
    "monitor store must not contain removed remote telemetry state",
  );

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All ENFORCED gates must report 0 warnings");
});
