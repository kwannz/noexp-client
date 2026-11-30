import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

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
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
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
  assert.match(ciYaml, /cargo test --workspace --locked/);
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
              'data: {"event":"harness:phase","payload":{"runId":"r1","phase":"calling"}}\n\n',
            ]),
            { status: 200, headers: { "Content-Type": "text/event-stream" } },
          );
        }
        return new Response(
          makeStream([
            'data: {"event":"harness:phase","payload":{"runId":"r1","phase":"completed"}}\n\n',
          ]),
          { status: 200, headers: { "Content-Type": "text/event-stream" } },
        );
      }
      return new Response("not found", { status: 404 });
    },
  });

  const unlisten = await sseClient.listen("harness:phase", (payload) => {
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

test("[Goal-1B] useGlobalShortcuts Escape stack covers all 10 new drawers and preserves top-most priority", async () => {
  const { resolveTopEscapeSurface } = await loadTsModule(
    "src/app/useGlobalShortcuts.ts",
    "useGlobalShortcuts.mjs",
  );

  const base = {
    modelPaletteOpen: false,
    feedbackDrawerOpen: false,
    monitorDrawerOpen: false,
    diagnosticsDrawerOpen: false,
    memoryDrawerOpen: false,
    pluginsDrawerOpen: false,
    rulesDrawerOpen: false,
    rolesDrawerOpen: false,
    skillsDrawerOpen: false,
    schedulesDrawerOpen: false,
    tasksDrawerOpen: false,
    settingsDrawerOpen: false,
    sshDrawerOpen: false,
    budgetDrawerOpen: false,
    isCompactViewport: false,
    splitOpen: false,
    sidebarOpen: false,
  };

  assert.equal(resolveTopEscapeSurface(base), null);
  assert.equal(
    resolveTopEscapeSurface({ ...base, feedbackDrawerOpen: true, monitorDrawerOpen: true }),
    "feedback",
  );
  assert.equal(
    resolveTopEscapeSurface({ ...base, monitorDrawerOpen: true, diagnosticsDrawerOpen: true }),
    "monitor",
  );
  for (const [prop, expected] of [
    ["diagnosticsDrawerOpen", "diagnostics"],
    ["memoryDrawerOpen", "memory"],
    ["pluginsDrawerOpen", "plugins"],
    ["rulesDrawerOpen", "rules"],
    ["rolesDrawerOpen", "roles"],
    ["skillsDrawerOpen", "skills"],
    ["schedulesDrawerOpen", "schedules"],
    ["tasksDrawerOpen", "tasks"],
  ]) {
    assert.equal(resolveTopEscapeSurface({ ...base, [prop]: true }), expected);
  }
  assert.equal(
    resolveTopEscapeSurface({
      ...base,
      modelPaletteOpen: true,
      feedbackDrawerOpen: true,
    }),
    "modelPalette",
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

  // Feature isolation (Rule 4), IME guard (D-01), §7.3 FullLogs confirm gate, and Rule 1 honest flush status
  const [authSrc, fbSrc, monSrc, monStoreSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/features/auth/WebUnlockScreen.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/features/feedback/FeedbackDrawer.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/features/monitor/MonitorDrawer.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/features/monitor/store.ts"), "utf8"),
  ]);
  assert.match(authSrc, /isImeComposing\(/);
  assert.match(fbSrc, /isImeComposing\(/);
  assert.doesNotMatch(authSrc, /@\/features\/(feedback|monitor|diagnostics|chat)/);
  assert.doesNotMatch(fbSrc, /@\/features\/(auth|monitor|diagnostics|chat)/);
  assert.doesNotMatch(monSrc, /@\/features\/(auth|feedback|diagnostics|chat)/);
  assert.match(
    monSrc,
    /pendingFullLogsConfirm/,
    "MonitorDrawer must gate full_logs behind explicit confirmation before saving",
  );
  assert.match(
    monSrc,
    /loadTelemetryPreview\("full_logs"\)/,
    "MonitorDrawer must support previewing full_logs payload before enabling",
  );
  assert.match(
    monStoreSrc,
    /const sent = await ipc\.flushTelemetryNow\(\)/,
    "monitor store must check boolean result of flushTelemetryNow",
  );
  assert.match(
    monStoreSrc,
    /sent \? "flushed" : "skipped"/,
    "monitor store must honestly distinguish flushed vs skipped",
  );

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All 8 ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All 8 ENFORCED gates must report 0 warnings");
});
