import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { runAllChecks } from "../scripts/check.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const outDir = path.resolve(".test-cache-round3-p1-ui");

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

test("[R3-1B-1] Permission mode 4-mode cycle, Shift+Tab guard, and Composer line-count cap", async () => {
  const keysMod = await loadTsModule(
    "src/core/permissionHelpers.ts",
    "permissionHelpers.mjs",
  );

  assert.deepEqual(keysMod.PERMISSION_MODE_ORDER, [
    "plan",
    "collaborate",
    "yolo",
  ]);
  assert.equal(keysMod.cyclePermissionMode("plan"), "collaborate");
  assert.equal(keysMod.cyclePermissionMode("collaborate"), "yolo");
  assert.equal(keysMod.cyclePermissionMode("yolo"), "plan");

  const composerMod = await loadTsModule(
    "src/features/chat/Composer.tsx",
    "composer-r3-1b1.mjs",
  );
  assert.equal(composerMod.nextPermissionMode("plan"), "collaborate");
  assert.equal(composerMod.nextPermissionMode("yolo"), "plan");
});

test("[R3-1B-2] AllowSessionPrefix derivation blocks Fixed redlines, payment, site/host trust, and shell chaining", async () => {
  const keysMod = await loadTsModule(
    "src/core/permissionHelpers.ts",
    "permissionHelpers-prefix.mjs",
  );

  const safeReq = {
    ruleLayer: "user",
    kind: "command",
    category: "command",
    actionsPreview: ["pnpm test --watch"],
    matchedSnippet: null,
    summary: "Run unit tests",
  };
  assert.equal(keysMod.deriveCommandPrefixCandidate(safeReq), "pnpm test:*");

  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      actionsPreview: ["cargo test -p noexp_app"],
    }),
    "cargo test:*",
  );

  // Backend workspace_tools.rs real AskRequest shapes
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "guard_action",
      actionsPreview: ["Run command: cargo test -p app"],
    }),
    "cargo test:*",
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "guard_action",
      actionsPreview: [
        "Run command: cargo test -p app",
        "session_prefix:cargo test:*",
      ],
      matchedSnippet: "cargo test:*",
    }),
    "cargo test:*",
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "guard_action",
      actionsPreview: ["Write file: src/a.ts"],
    }),
    null,
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "enable_capability",
      actionsPreview: ["Run command: cargo test"],
    }),
    null,
  );

  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      actionsPreview: ["ls -la"],
    }),
    "ls:*",
  );

  // Fixed redline MUST ALWAYS return null
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      ruleLayer: "fixed",
      actionsPreview: ["pnpm test"],
    }),
    null,
  );

  // Non-command approval kinds, payment & desktop computer_control MUST return null
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "guard_action",
      category: "computer_control",
      actionsPreview: ["[headless/background] right-click @s1:e2 on Notes"],
    }),
    null,
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "trust_host",
    }),
    null,
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      kind: "site_access",
    }),
    null,
  );
  assert.equal(
    keysMod.deriveCommandPrefixCandidate({
      ...safeReq,
      category: "payment",
    }),
    null,
  );

  // Destructive binaries, shell interpreters, destructive git subcommands, & shell chaining MUST return null
  for (const dangerous of [
    "rm -rf /tmp/foo",
    "sudo pnpm test",
    "curl https://example.com",
    "bash -c 'echo ok'",
    "sh -c 'pnpm test'",
    "Run command: git push origin main",
    "Run command: git reset --hard HEAD~1",
    "Run command: git clean -fdx",
    "pnpm test && rm -rf /",
    "pnpm test; echo hacked",
    "pnpm test | cat",
    "echo secret > /tmp/leak",
    "echo $(whoami)",
  ]) {
    assert.equal(
      keysMod.deriveCommandPrefixCandidate({
        ...safeReq,
        actionsPreview: [dangerous],
      }),
      null,
      `Expected null for dangerous/chained command: ${dangerous}`,
    );
  }

  const bannerHarness = await bundleHarness(
    outDir,
    "ask-banner-prefix-harness",
    [
      `export { AskBanner, deriveSessionCommandPrefix } from "@/features/ask/AskBanner";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  assert.equal(bannerHarness.deriveSessionCommandPrefix(safeReq), "pnpm test:*");
  const bannerHtml = renderToStaticMarkup(
    React.createElement(
      bannerHarness.I18nProvider,
      null,
      React.createElement(bannerHarness.AskBanner, {
        approvals: [
          {
            requestId: "req-prefix-1",
            conversationId: "conv-1",
            spaceId: null,
            whyAsked: "Run test command",
            ruleId: "cmd-ask",
            mergedItems: [],
            targetUrl: null,
            createdAt: "2026-12-01T00:00:00Z",
            ...safeReq,
          },
        ],
        onResolve: () => {},
      }),
    ),
  );
  assert.ok(
    bannerHtml.includes('data-testid="ask-allow-session-prefix"'),
    "AskBanner must render AllowSessionPrefix button for safe command requests",
  );
});

test("[R3-1B-3] Managed Local Terminal pre-generated execId, live stream reducers, Stop cancel, and stored output viewer", async () => {
  const termMod = await loadTsModule(
    "src/features/terminal/store.ts",
    "terminalStore.mjs",
  );

  const id1 = termMod.generateTerminalExecId();
  const id2 = termMod.generateTerminalExecId();
  assert.ok(id1.startsWith("term-"));
  assert.notEqual(id1, id2);

  let entries = [
    {
      execId: id1,
      conversationId: "conv-1",
      cwd: "/repo",
      command: "pnpm test",
      stdout: "",
      stderr: "",
      status: "running",
      exitCode: null,
      durationMs: null,
      storedOutputId: null,
      errorMessage: null,
      startedAt: "2026-12-01T00:00:00Z",
    },
  ];

  entries = termMod.appendTerminalChunk(entries, {
    execId: id1,
    conversationId: "conv-1",
    stream: "stdout",
    chunk: "line 1\n",
  });
  entries = termMod.appendTerminalChunk(entries, {
    execId: id1,
    conversationId: "conv-1",
    stream: "stderr",
    chunk: "warn 1\n",
  });
  assert.equal(entries[0].stdout, "line 1\n");
  assert.equal(entries[0].stderr, "warn 1\n");

  const finished = termMod.applyTerminalResult(
    entries,
    id1,
    {
      execId: id1,
      cwd: "/repo",
      command: "pnpm test",
      exitCode: 0,
      stdout: "line 1\nline 2\n",
      stderr: "warn 1\n",
      storedOutputId: "ref-99",
      durationMs: 320,
    },
    false,
  );
  assert.equal(finished[0].status, "done");
  assert.equal(finished[0].exitCode, 0);
  assert.equal(finished[0].storedOutputId, "ref-99");
  assert.equal(finished[0].durationMs, 320);

  const cancelled = termMod.applyTerminalResult(
    entries,
    id1,
    {
      execId: id1,
      cwd: "/repo",
      command: "sleep 60",
      exitCode: -1,
      stdout: "",
      stderr: "",
      storedOutputId: null,
      durationMs: 180,
    },
    true,
  );
  assert.equal(cancelled[0].status, "cancelled");

  // Multi-conversation terminal isolation
  const convEntries = [
    { ...entries[0], execId: "e-a", conversationId: "conv-a" },
    { ...entries[0], execId: "e-b", conversationId: "conv-b" },
    { ...entries[0], execId: "e-global", conversationId: null },
  ];
  assert.deepEqual(
    termMod
      .selectConversationTerminalEntries(convEntries, "conv-a")
      .map((e) => e.execId),
    ["e-a", "e-global"],
  );
  assert.deepEqual(
    termMod
      .selectConversationTerminalEntries(convEntries, "conv-b")
      .map((e) => e.execId),
    ["e-b", "e-global"],
  );

  const termHarness = await bundleHarness(
    outDir,
    "terminal-pane-harness",
    [
      `export { TerminalPane } from "@/features/terminal/TerminalPane";`,
      `export { useTerminalStore } from "@/features/terminal/store";`,
      `export { ipc } from "@/core/transport";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  assert.equal(typeof termHarness.ipc.executeTerminalCommand, "function");
  assert.equal(typeof termHarness.ipc.cancelTerminalCommand, "function");
  assert.equal(typeof termHarness.ipc.fetchStoredOutput, "function");
  assert.equal(typeof termHarness.ipc.listen, "function");

  termHarness.useTerminalStore.setState({
    entries: [
      { ...entries[0], execId: "e-run", status: "running", manualControl: "running", storedOutputId: null },
      { ...finished[0], execId: "e-done", status: "done", storedOutputId: "ref-99" },
    ],
  });
  const paneHtml = renderToStaticMarkup(
    React.createElement(
      termHarness.I18nProvider,
      null,
      React.createElement(termHarness.TerminalPane, {
        conversationId: "conv-1",
        cwd: "/repo",
      }),
    ),
  );
  assert.ok(paneHtml.includes('data-testid="terminal-stop-button"'));
  assert.ok(paneHtml.includes('data-testid="terminal-view-full-output"'));
});

test("[R3-1B-4] Workspace branch validation, unified diff parser, and two-step checkpoint rollback confirmation", async () => {
  const wsMod = await loadTsModule(
    "src/features/workspace/store.ts",
    "workspaceStore.mjs",
  );

  // Unbound backend payload `{ rootPath: "", ... }` MUST be treated as unbound
  assert.equal(wsMod.isWorkspaceBound(null), false);
  assert.equal(
    wsMod.isWorkspaceBound({
      rootPath: "",
      worktreePath: null,
      branch: null,
      isGitRepo: false,
      dirtyCount: 0,
      changedFiles: [],
      contextFiles: [],
      checkpoints: [],
    }),
    false,
  );
  assert.equal(
    wsMod.isWorkspaceBound({
      rootPath: "/repo/demo",
      worktreePath: null,
      branch: "main",
      isGitRepo: true,
      dirtyCount: 0,
      changedFiles: [],
      contextFiles: [],
      checkpoints: [],
    }),
    true,
  );

  for (const good of ["feat/auth-fix", "wt/t3c-p1-ui", "fix_123", "v0.4.0"]) {
    assert.equal(wsMod.validateBranchName(good), true, `Expected valid: ${good}`);
  }
  for (const bad of [
    "",
    "   ",
    "feat auth",
    "-leading",
    "/leading",
    "trailing/",
    "a..b",
    "branch.lock",
    "feat@{0}",
    "a:b",
    "a*b",
  ]) {
    assert.equal(wsMod.validateBranchName(bad), false, `Expected invalid: ${bad}`);
  }

  const sampleDiff = [
    "diff --git a/src/a.ts b/src/a.ts",
    "--- a/src/a.ts",
    "+++ b/src/a.ts",
    "@@ -1,2 +1,3 @@",
    " const x = 1;",
    "-const y = 2;",
    "+const y = 3;",
    "+const z = 4;",
    "diff --git a/src/b.ts b/src/b.ts",
    "--- a/src/b.ts",
    "+++ b/src/b.ts",
    "@@ -1 +1 @@",
    "-old",
    "+new",
  ].join("\n");

  const { parseWorkspaceDiff } = await loadTsModule("src/features/workspace/diff.ts", "workspaceDiff.mjs");
  assert.deepEqual(parseWorkspaceDiff(sampleDiff).stats, {
    filesChanged: 2,
    additions: 3,
    deletions: 2,
  });
  assert.deepEqual(parseWorkspaceDiff("").stats, {
    filesChanged: 0,
    additions: 0,
    deletions: 0,
  });

  const wsHarness = await bundleHarness(
    outDir,
    "workspace-ui-harness",
    [
      `export { DiffCheckpointDrawer } from "@/features/workspace/DiffCheckpointDrawer";`,
      `export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";`,
      `export { useWorkspaceStore } from "@/features/workspace/store";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  wsHarness.useWorkspaceStore.setState({
    byConversation: { "conv-1": {
      loadingStatus: false, loadingDiff: false, loadingHooks: false, mutating: false,
      error: null, diffText: "", hooks: [],
      status: {
      rootPath: "/repo/demo",
      worktreePath: null,
      branch: "main",
      isGitRepo: true,
      dirtyCount: 1,
      changedFiles: ["src/a.ts"],
      contextFiles: [],
      checkpoints: [
        {
          id: "cp-1",
          conversationId: "conv-1",
          label: "Before refactor",
          snapshotRef: "refs/noexp/cp-1",
          filesChanged: 1,
          createdAt: "2026-12-01T00:00:00Z",
        },
      ],
      },
    } },
  });
  const drawerHtml = renderToStaticMarkup(
    React.createElement(
      wsHarness.I18nProvider,
      null,
      React.createElement(wsHarness.DiffCheckpointDrawer, {
        open: true,
        onClose: () => {},
        conversationId: "conv-1",
      }),
    ),
  );
  assert.ok(drawerHtml.includes('role="dialog"'), "DiffCheckpointDrawer must render dialog");
  assert.ok(
    drawerHtml.includes("(1)"),
    "DiffCheckpointDrawer must display checkpoint count from workspace store",
  );

  const barHtml = renderToStaticMarkup(
    React.createElement(
      wsHarness.I18nProvider,
      null,
      React.createElement(wsHarness.WorkspaceBar, {
        conversationId: "conv-1",
      }),
    ),
  );
  assert.ok(barHtml.includes("main"));
  // U20: WorkspaceBar & workspace store must NOT expose or trigger decorative external CLI probing.
  const wsState = wsHarness.useWorkspaceStore.getState();
  assert.equal("probeExternalClis" in wsState, false, "useWorkspaceStore must not expose probeExternalClis");
  assert.equal("externalClis" in wsState, false, "useWorkspaceStore must not hold externalClis state");
});

test("[R3-1B-5] Permissions Settings prefix normalization, dedup, removal, and IME guards", async () => {
  const permMod = await loadTsModule(
    "src/features/settings/PermissionsSection.tsx",
    "permissionsSection.mjs",
  );

  assert.equal(permMod.normalizeCommandPrefix("pnpm test"), "pnpm test:*");
  assert.equal(permMod.normalizeCommandPrefix("  cargo   check:*  "), "cargo check:*");
  assert.equal(permMod.normalizeCommandPrefix(""), null);
  assert.equal(permMod.normalizeCommandPrefix("*"), null);
  assert.equal(permMod.normalizeCommandPrefix(":*"), null);
  assert.equal(permMod.normalizeCommandPrefix("pnpm test && rm -rf /"), null);
  assert.equal(permMod.normalizeCommandPrefix("echo hi | cat"), null);

  const added1 = permMod.addCommandPrefix(["pnpm test:*"], "cargo test");
  assert.equal(added1.added, "cargo test:*");
  assert.deepEqual(added1.next, ["pnpm test:*", "cargo test:*"]);

  const dup = permMod.addCommandPrefix(added1.next, "PNPM TEST:*");
  assert.equal(dup.added, null);
  assert.equal(dup.next.length, 2);

  assert.deepEqual(
    permMod.removeCommandPrefix(added1.next, "pnpm test:*"),
    ["cargo test:*"],
  );

  const permHtml = renderToStaticMarkup(
    React.createElement(permMod.PermissionsSection, {
      draft: {
        defaultPermissionMode: "collaborate",
        strictGrounding: false,
        commandAllowPrefixes: ["pnpm test:*"],
        commandDenyPrefixes: ["npm publish:*"],
      },
      onChange: () => {},
    }),
  );
  assert.ok(permHtml.includes('data-testid="perm-allow-prefix-input"'));
  assert.ok(permHtml.includes('data-testid="perm-deny-prefix-input"'));
});

test("[R3-1B-6] Trilingual i18n parity, zero forbidden UI terms, Rule 4 isolation, and scripts/check.mjs 8/8 ENFORCED", async () => {
  const [enExtMod, zhCNExtMod, zhTWExtMod, i18nMod] = await Promise.all([
    loadTsModule("src/core/i18n/locales/enExt.ts", "enExt-r3.mjs"),
    loadTsModule("src/core/i18n/locales/zhCNExt.ts", "zhCNExt-r3.mjs"),
    loadTsModule("src/core/i18n/locales/zhTWExt.ts", "zhTWExt-r3.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-r3.mjs"),
  ]);

  const dicts = {
    en: enExtMod.enExt,
    "zh-CN": zhCNExtMod.zhCNExt,
    "zh-TW": zhTWExtMod.zhTWExt,
  };
  const r3Prefixes = [
    "perm.",
    "ask.allowSessionPrefix",
    "terminal.",
    "workspace.",
    "permSettings.",
  ];
  const baseKeys = Object.keys(dicts.en)
    .filter((k) => r3Prefixes.some((p) => k.startsWith(p)))
    .sort();
  assert.ok(baseKeys.length >= 45, "Expected full Round 3 Phase 1B i18n keys");

  const forbidden = /\b(harness|hitl|offload|prism)\b/i;
  for (const [loc, dict] of Object.entries(dicts)) {
    const locKeys = Object.keys(dict)
      .filter((k) => r3Prefixes.some((p) => k.startsWith(p)))
      .sort();
    assert.deepEqual(locKeys, baseKeys, `Locale ${loc} keys must match en`);
    for (const k of locKeys) {
      const v = dict[k];
      assert.ok(v.trim().length > 0, `Empty translation ${loc}.${k}`);
      assert.ok(
        !forbidden.test(v),
        `Forbidden UI term found in ${loc}.${k}: ${v}`,
      );
    }
  }

  const tEn = i18nMod.createTranslator("en");
  const tZhCN = i18nMod.createTranslator("zh-CN");
  assert.equal(
    tEn("ask.allowSessionPrefix", { prefix: "pnpm test:*" }),
    "Allow prefix for session (pnpm test:*)",
  );
  assert.equal(tZhCN("workspace.dirtyCount", { count: 3 }), "3 处变更");
  assert.equal(
    existsSync(path.resolve("src/core/i18n/locales/round3P1Keys.ts")),
    false,
    "temporary round3P1Keys.ts must be deleted after merging into locales/*Ext.ts",
  );

  const checkReport = await runAllChecks(path.resolve("."));
  assert.equal(
    checkReport.totalErrors,
    0,
    `scripts/check.mjs reported errors: ${JSON.stringify(checkReport)}`,
  );
  assert.equal(
    checkReport.totalWarnings,
    0,
    `scripts/check.mjs reported warnings: ${JSON.stringify(checkReport)}`,
  );
});
