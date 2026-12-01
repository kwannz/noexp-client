import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { runAllChecks } from "../scripts/check.mjs";

const outDir = path.resolve(".test-cache-v041-audit-fixes");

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

test("[v0.4.1-P0] index.html removes blocking Google Fonts links while preserving exact inline theme script SHA-256 CSP hash", async () => {
  const [html, tauriConfRaw] = await Promise.all([
    readFile(path.resolve("index.html"), "utf8"),
    readFile(path.resolve("crates/desktop/tauri.conf.json"), "utf8"),
  ]);

  assert.doesNotMatch(html, /fonts\.googleapis\.com/i);
  assert.doesNotMatch(html, /fonts\.gstatic\.com/i);

  const scriptMatch = /<script>([\s\S]*?)<\/script>/.exec(html);
  assert.ok(scriptMatch, "Inline theme <script> must remain in index.html");
  const digest = createHash("sha256")
    .update(scriptMatch[1], "utf8")
    .digest("base64");

  const tauriConf = JSON.parse(tauriConfRaw);
  const csp = tauriConf?.app?.security?.csp ?? "";
  assert.ok(
    csp.includes(`'sha256-${digest}'`),
    `Inline theme script SHA-256 ('sha256-${digest}') must match Tauri CSP: ${csp}`,
  );
});

test("[v0.4.1-P1] WorkflowDrawer flushes dirty plan draft before calling approveWorkflowPlan", async () => {
  const drawerSrc = await readFile(
    path.resolve("src/features/workflows/WorkflowDrawer.tsx"),
    "utf8",
  );
  const approveBlock =
    /const handleApprove = async \(\) => \{([\s\S]*?)\n  \};/.exec(drawerSrc);
  assert.ok(approveBlock, "Expected handleApprove in WorkflowDrawer.tsx");
  assert.match(approveBlock[1], /isWorkflowDraftDirty\(/);
  assert.match(approveBlock[1], /buildWorkflowPlanPayload\(/);
  assert.match(approveBlock[1], /await saveWorkflowPlan\(/);
  assert.match(approveBlock[1], /await approveWorkflowPlan\(/);
});

test("[v0.4.1-P2] isUserApprovalDecline strictly matches GRD-001 and describeAppError separates GRD-* policy blocks & 401 unauthorized", async () => {
  const errMod = await loadTsModule("src/core/errors/index.ts", "errors.mjs");

  // GRD-001 and explicit user decline phrases -> true
  assert.equal(
    errMod.isUserApprovalDecline({ code: "GRD-001", message: "Rejected by user" }),
    true,
  );
  assert.equal(
    errMod.isUserApprovalDecline("Approval rejected by user"),
    true,
  );

  // Security / sandbox / Read-Before-Edit blocks MUST NEVER be treated as user decline
  for (const code of ["GRD-002", "GRD-030", "GRD-031", "GRD-032", "GRD-040"]) {
    assert.equal(
      errMod.isUserApprovalDecline({
        code,
        message: `Blocked by policy (${code})`,
        detail: "Read file before editing",
      }),
      false,
      `${code} must NOT be classified as user approval decline`,
    );
  }

  const fakeT = (key, vars) =>
    vars ? `${key}:${JSON.stringify(vars)}` : key;

  // GRD-040 Read-Before-Edit must NOT render error.grd.summary ("user declined") or leak file paths
  const rbeView = errMod.describeAppError(
    {
      code: "GRD-040",
      class: "user_fixable",
      message:
        "Read-Before-Edit blocked write to src/a.ts [crates/core/src/guard/grounding.rs:142]",
      detail: "must read first",
    },
    fakeT,
  );
  assert.notEqual(rbeView.summary, "error.grd.summary");
  assert.notEqual(rbeView.summary, "error.input.summary");
  assert.doesNotMatch(rbeView.summary, /crates\/core\/src/);
  assert.match(rbeView.summary, /Read-Before-Edit/);

  // 401 unauthorized (even with class: "user_fixable" from httpShell) must NOT render error.input.summary
  const auth401View = errMod.describeAppError(
    {
      code: "SRV-401",
      class: "user_fixable",
      message: "Unauthorized (HTTP 401)",
      detail: "Session expired",
    },
    fakeT,
  );
  assert.notEqual(auth401View.summary, "error.input.summary");
  assert.match(auth401View.summary, /auth\.sessionExpiredNote/);
  assert.equal(auth401View.nextStep, "auth.unlockSubtitle");

  const raw401View = errMod.describeAppError(
    {
      code: "UI-001",
      class: "user_fixable",
      httpStatus: 401,
      message: "Request failed: 401 Unauthorized",
    },
    fakeT,
  );
  assert.notEqual(raw401View.summary, "error.input.summary");
  assert.match(raw401View.summary, /auth\.sessionExpiredNote/);
});

test("[v0.4.1-P2] Grounding warnings persist across reloads with bounded storage and corrupt-JSON resilience", async () => {
  const wsActionsMod = await loadTsModule(
    "src/app/useCodeWorkspaceActions.ts",
    "codeWorkspaceActions.mjs",
  );

  const mem = new Map();
  const fakeStorage = {
    getItem: (k) => (mem.has(k) ? mem.get(k) : null),
    setItem: (k, v) => {
      mem.set(k, String(v));
    },
  };

  wsActionsMod.savePersistedGroundingWarnings(
    {
      "msg-1": ["Claimed tests passed without exit_code == 0 receipt"],
      "msg-empty": [],
    },
    fakeStorage,
  );
  assert.deepEqual(wsActionsMod.loadPersistedGroundingWarnings(fakeStorage), {
    "msg-1": ["Claimed tests passed without exit_code == 0 receipt"],
  });

  // Bounded eviction keeps most recent entries
  const many = {};
  for (let i = 0; i < 10; i++) {
    many[`m-${i}`] = [`warn ${i}`];
  }
  const bounded = wsActionsMod.savePersistedGroundingWarnings(
    many,
    fakeStorage,
    3,
  );
  assert.deepEqual(Object.keys(bounded), ["m-7", "m-8", "m-9"]);

  // Corrupt JSON degrades gracefully to empty map
  fakeStorage.setItem(wsActionsMod.GROUNDING_WARNINGS_STORAGE_KEY, "{bad-json");
  assert.deepEqual(wsActionsMod.loadPersistedGroundingWarnings(fakeStorage), {});
});

test("[v0.4.1-P2] WebSessionBridge handles secondary #token= hashchange unlock & resyncs tasks/workflow/workspace; App avoids locale-switch reset & mount 150ms fetch", async () => {
  const bridgeMod = await loadTsModule(
    "src/app/useWebSessionBridge.ts",
    "webSessionBridge.mjs",
  );

  let replacedUrl = null;
  let exchangedToken = null;
  let unlocked = false;
  let errorNotice = null;

  const ok = await bridgeMod.processHashUnlockUrl({
    href: "http://127.0.0.1:3210/#token=sec-code-99",
    replaceUrl: (url) => {
      replacedUrl = url;
    },
    exchangeCode: async (token) => {
      exchangedToken = token;
      return "csrf-ok";
    },
    onUnlocked: () => {
      unlocked = true;
    },
    onError: (n) => {
      errorNotice = n;
    },
  });

  assert.equal(ok, true);
  assert.equal(exchangedToken, "sec-code-99");
  assert.equal(replacedUrl, "http://127.0.0.1:3210/");
  assert.equal(unlocked, true);
  assert.equal(errorNotice, null);

  // Invalid token surfaces AuthRequiredNotice instead of swallowing
  const failed = await bridgeMod.processHashUnlockUrl({
    href: "http://127.0.0.1:3210/#bootstrap_token=bad-code",
    exchangeCode: async () => {
      throw { code: "SRV-401", message: "Invalid access code" };
    },
    onUnlocked: () => {
      assert.fail("Should not unlock on rejected token");
    },
    onError: (n) => {
      errorNotice = n;
    },
  });
  assert.equal(failed, false);
  assert.equal(errorNotice?.code, "SRV-401");

  const [bridgeSrc, appSrc, eventsSrc] = await Promise.all([
    readFile(path.resolve("src/app/useWebSessionBridge.ts"), "utf8"),
    readFile(path.resolve("src/App.tsx"), "utf8"),
    readFile(path.resolve("src/app/useHarnessEvents.ts"), "utf8"),
  ]);

  // SSE reconnect resyncs background tasks, workflow, and workspace + listens to hashchange
  assert.match(bridgeSrc, /useWorkflowStore\s*\.getState\(\)\s*\.refreshTasks\(\)/);
  assert.match(bridgeSrc, /useWorkflowStore\s*\.getState\(\)\s*\.refreshWorkflow\(convId\)/);
  assert.match(bridgeSrc, /useWorkspaceStore\s*\.getState\(\)\s*\.refreshStatus\(convId\)/);
  assert.match(bridgeSrc, /addEventListener\("hashchange"/);

  // App.tsx stays < 965 lines, bootstrap deps exclude locale-bound showToast/handleSyncModels,
  // and search effect skips initial mount & locked state
  const appLines = appSrc.split("\n").length;
  assert.ok(appLines < 965, `App.tsx must stay under 965 lines (got ${appLines})`);
  assert.match(appSrc, /\}, \[bootstrapNonce, setModels, setSelectedModelId\]\);/);
  assert.match(appSrc, /if \(searchQuery === prevSearchQueryRef\.current\) return;/);
  assert.match(appSrc, /if \(webAuthNotice\) return;/);

  // useHarnessEvents passes full HarnessErrorPayload to preserve errorCode (GRD-001 vs GRD-040)
  assert.match(eventsSrc, /isUserApprovalDecline\(ev\)/);
  assert.match(eventsSrc, /\{ err: ev, runId: ev\.runId \}/);

  const checkReport = await runAllChecks(path.resolve("."));
  assert.equal(
    checkReport.totalErrors,
    0,
    `scripts/check.mjs errors: ${JSON.stringify(checkReport)}`,
  );
  assert.equal(
    checkReport.totalWarnings,
    0,
    `scripts/check.mjs warnings: ${JSON.stringify(checkReport)}`,
  );
});
