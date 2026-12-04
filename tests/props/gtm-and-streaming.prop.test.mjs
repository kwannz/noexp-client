/**
 * 职责：`GTM-01..04`、`STREAM-60HZ` 与 `createResourceStore::runSave` 的 `fast-check` 全称属性与 SSR 契约测试。
 * 边界与依赖：位于 `tests/props/`，通过 `bundleHarness` 加载真实前端模块与三语字典，零源码文本扫描与零外部网络依赖。
 * 核心不变量/约束：覆盖并发 `runSave` 单调写锁、8 类网关拒答恢复映射、6 类账户态与本机能力就绪度、`StreamingBufferSlice` 引用稳定性及增量围栏状态机分块等价性。
 */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import fc from "fast-check";
import { bundleHarness } from "../helpers/ssr.mjs";

const cacheRoot = path.resolve(".test-cache");
await mkdir(cacheRoot, { recursive: true });
const outDir = await mkdtemp(path.join(cacheRoot, "gtm-and-streaming-prop-"));
test.after(() => rm(outDir, { recursive: true, force: true }));

const mod = await bundleHarness(outDir, "gtm-and-streaming-harness", [
  'export { createResourceStore } from "@/core/createResourceStore";',
  'export { recoveryActionForErrorCode } from "@/core/account/recovery";',
  'export { canSignInHere, describeBetaCredit, formatAccountMoney, initialAccountState, reduceAccount, resolveAccountDisplayState } from "@/core/account/accountFlow";',
  'export { deriveCapabilityReadiness } from "@/core/account/readiness";',
  'export { createRunStreamCoordinator, insertSendPlaceholderNodes } from "@/app/runStreamBuffer";',
  'export { useRunStore } from "@/core/runStore";',
  'export { useStreamingBufferStore } from "@/features/chat/store";',
  'export { createStreamingBlockScanner, splitStreamingBlocks } from "@/features/chat/StreamingMessage";',
  'export { TopNav } from "@/app/TopNav";',
  'export { WorkspaceHomeActions } from "@/app/WorkspaceHome";',
  'export { ChatStream } from "@/features/chat/ChatStream";',
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
], { liveZustand: true });

const SAMPLE_PAGES = {
  purchase: "https://ai.noexp.net/purchase",
  keys: "https://ai.noexp.net/keys",
  connections: "https://ai.noexp.net/mcp",
};

const SAMPLE_STATUS_SIGNED_IN = {
  signedIn: true,
  setupNeeded: false,
  loginPending: null,
  hasApiKey: true,
  keySource: "app",
  suggestedDeviceName: "Studio Mac",
  pages: SAMPLE_PAGES,
};

const SAMPLE_SUMMARY = {
  balance: 4.5,
  currency: "USD",
  lowBalanceThreshold: 2,
  month: {
    start: "2026-12-01T00:00:00Z",
    end: "2027-01-01T00:00:00Z",
    timezone: "UTC",
    asOf: "2026-12-04T12:00:00Z",
    requests: 12,
    totalTokens: 24000,
    cost: 1.5,
    actualCost: 1.25,
  },
  betaCredit: { status: "granted", amount: 0.5, grantedAt: "2026-12-01T00:00:00Z" },
  appGroup: { id: 1, name: "NOEXP Default", platform: "openai" },
};

function stubNoexpAccount(statePatch) {
  return {
    ...mod.initialAccountState(),
    local: true,
    actionError: null,
    busy: false,
    remoteRevoked: null,
    credentialsBusy: false,
    canSaveSettings: () => true,
    saveSettings: async (fn) => fn(),
    retry: async () => undefined,
    refresh: async () => undefined,
    refreshStatus: async () => null,
    startSignIn: async () => undefined,
    cancel: async () => undefined,
    setup: async () => undefined,
    signOut: async () => undefined,
    ...statePatch,
  };
}

test("[PROP-RES-SAVE] createResourceStore::runSave keeps saving===true while any overlapping save is in flight and commits only latest saveGen", async () => {
  await fc.assert(
    fc.asyncProperty(
      fc.array(
        fc.record({
          ok: fc.boolean(),
          value: fc.integer({ min: 1, max: 100_000 }),
          notice: fc.option(fc.stringMatching(/^[a-z0-9-]{3,12}$/), { nil: null }),
        }),
        { minLength: 2, maxLength: 8 },
      ),
      fc.infiniteStream(fc.nat()),
      async (specs, rng) => {
        const deferreds = [];
        const useStore = mod.createResourceStore(({ runSave }) => ({
          value: 0,
          saveNext: () =>
            runSave(
              () =>
                new Promise((resolve, reject) => {
                  deferreds.push({ resolve, reject });
                }),
              false,
            ),
        }));

        const tasks = specs.map(() => useStore.getState().saveNext());
        assert.equal(deferreds.length, specs.length);
        assert.equal(useStore.getState().saving, true);

        const order = specs.map((_, idx) => idx);
        for (let i = order.length - 1; i > 0; i -= 1) {
          const j = rng.next().value % (i + 1);
          [order[i], order[j]] = [order[j], order[i]];
        }

        let remaining = specs.length;
        for (const idx of order) {
          const spec = specs[idx];
          if (spec.ok) deferreds[idx].resolve({ result: true, patch: { value: spec.value }, notice: spec.notice });
          else deferreds[idx].reject(new Error(`save-err-${spec.value}`));
          await Promise.resolve();
          await Promise.resolve();
          remaining -= 1;
          assert.equal(
            useStore.getState().saving,
            remaining > 0,
            `saving flag must equal (inFlight > 0); remaining=${remaining}`,
          );
        }

        const results = await Promise.all(tasks);
        const lastIdx = specs.length - 1;
        const lastSpec = specs[lastIdx];
        assert.equal(useStore.getState().saving, false);
        assert.equal(results[lastIdx], lastSpec.ok);
        if (lastSpec.ok) {
          assert.equal(useStore.getState().value, lastSpec.value);
          assert.equal(useStore.getState().notice, lastSpec.notice);
          assert.equal(useStore.getState().error, null);
        } else {
          assert.equal(useStore.getState().notice, null);
          assert.match(String(useStore.getState().error?.message ?? ""), new RegExp(`save-err-${lastSpec.value}`));
        }
      },
    ),
    { numRuns: 80 },
  );
});

test("[PROP-GTM-RECOVERY] recoveryActionForErrorCode maps all 8 refusal codes deterministically and renders trilingual inline CTAs", () => {
  const expectedMap = new Map([
    ["NET-055", { kind: "top_up", labelKey: "account.purchase" }],
    ["NET-058", { kind: "top_up", labelKey: "account.purchase" }],
    ["NET-059", { kind: "top_up", labelKey: "account.purchase" }],
    ["ACC-006", { kind: "sign_in", labelKey: "account.signInHero" }],
    ["NET-050", { kind: "sign_in", labelKey: "account.signInHero" }],
    ["NET-053", { kind: "sign_in", labelKey: "account.signInHero" }],
    ["NET-051", { kind: "open_settings", labelKey: "toast.openSettings" }],
    ["NET-052", { kind: "open_settings", labelKey: "toast.openSettings" }],
  ]);

  for (const [code, expected] of expectedMap.entries()) {
    assert.deepEqual(mod.recoveryActionForErrorCode(code), expected);
    assert.deepEqual(mod.recoveryActionForErrorCode(`  ${code.toLowerCase()}  `), expected);
  }
  for (const nonAccountCode of ["NET-060", "NET-061", "NET-062", "", null, undefined]) {
    assert.equal(mod.recoveryActionForErrorCode(nonAccountCode), null);
  }

  fc.assert(
    fc.property(fc.string({ maxLength: 32 }), (raw) => {
      const normalized = raw.trim().toUpperCase();
      const actual = mod.recoveryActionForErrorCode(raw);
      if (expectedMap.has(normalized)) {
        assert.deepEqual(actual, expectedMap.get(normalized));
      } else {
        assert.equal(actual, null);
      }
    }),
    { numRuns: 200 },
  );

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = mod.createTranslator(locale);
    for (const [code, expected] of expectedMap.entries()) {
      const html = renderToStaticMarkup(
        React.createElement(
          mod.I18nProvider,
          { initialLocale: locale },
          React.createElement(mod.ChatStream, {
            emptyView: null,
            conversationId: "conv-rec",
            activePath: [],
            nodes: {},
            activePreset: null,
            streamingMessageId: null,
            harnessPhase: "idle",
            hasApiKey: true,
            scrollSignal: 0,
            turnError: { code, message: "refused" },
            purchaseUrl: SAMPLE_PAGES.purchase,
            onOpenSettings: () => undefined,
            onSwitchBranch: () => undefined,
            onRetryWithModel: () => undefined,
            onToggleMute: () => undefined,
            onPreviewArtifact: () => undefined,
            onQuickPrompt: () => undefined,
            onRetryTurn: () => undefined,
          }),
        ),
      );
      assert.ok(html.includes('data-testid="chat-turn-error-card"'), `${locale} ${code} error card`);
      assert.ok(html.includes(`data-error-code="${code}"`), `${locale} ${code} code attr`);
      assert.ok(html.includes(`data-recovery-kind="${expected.kind}"`), `${locale} ${code} recovery kind`);
      assert.ok(html.includes(t(expected.labelKey)), `${locale} ${code} CTA copy`);
    }
  }
});

test("[PROP-GTM-ACCOUNT] resolveAccountDisplayState covers all 6 states with zero fabricated balances across TopNav and WorkspaceHome", () => {
  const lanState = mod.resolveAccountDisplayState(mod.initialAccountState(), false);
  assert.equal(lanState.kind, "lan");

  const signingInRaw = mod.reduceAccount(mod.initialAccountState(), {
    type: "started",
    started: { loginId: "l-1", authorizeUrl: "https://ai.noexp.net/auth", opened: true, expiresAt: "2026-12-05T00:00:00Z" },
  });
  assert.equal(mod.resolveAccountDisplayState(signingInRaw, true).kind, "signing_in");
  assert.equal(mod.resolveAccountDisplayState(mod.initialAccountState(), true).kind, "signed_out");

  const signedInNoSummary = {
    ...mod.reduceAccount(mod.initialAccountState(), {
      type: "status",
      generation: 0,
      status: SAMPLE_STATUS_SIGNED_IN,
    }),
    local: true,
  };
  assert.equal(mod.resolveAccountDisplayState(signedInNoSummary, true).kind, "balance_unavailable");

  fc.assert(
    fc.property(
      fc.double({ min: 0, max: 10_000, noNaN: true, noDefaultInfinity: true }),
      fc.option(fc.double({ min: 0.01, max: 500, noNaN: true, noDefaultInfinity: true }), { nil: null }),
      (balance, threshold) => {
        const st = {
          ...signedInNoSummary,
          summary: { ...SAMPLE_SUMMARY, balance, lowBalanceThreshold: threshold },
        };
        const resolved = mod.resolveAccountDisplayState(st, true);
        const expectedLow = threshold !== null ? balance < threshold : balance <= 0;
        assert.equal(resolved.kind, expectedLow ? "balance_low" : "balance_ok");
      },
    ),
    { numRuns: 150 },
  );

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = mod.createTranslator(locale);
    const unavailableNav = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        { initialLocale: locale },
        React.createElement(mod.TopNav, {
          sidebarOpen: true,
          onToggleSidebar: () => undefined,
          activeModelId: "gpt-6.1-terra",
          activeModel: null,
          onToggleModelPalette: () => undefined,
          splitOpen: false,
          hasReadyArtifact: false,
          onToggleSplit: () => undefined,
          config: null,
          resolvedTheme: "light",
          onToggleQuickTheme: () => undefined,
          pendingApprovalCount: 0,
          gatewayConnected: true,
          account: signedInNoSummary,
        }),
      ),
    );
    assert.ok(unavailableNav.includes('data-balance-state="balance_unavailable"'));
    assert.ok(unavailableNav.includes(t("account.balanceUnavailableShort")));
    assert.ok(!unavailableNav.includes("$0.00"), "must never fabricate $0.00 when summary is unavailable");

    const lowAccount = stubNoexpAccount({
      ...signedInNoSummary,
      summary: { ...SAMPLE_SUMMARY, balance: 0.42, lowBalanceThreshold: 2 },
    });
    const lowNav = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        { initialLocale: locale },
        React.createElement(mod.TopNav, {
          sidebarOpen: true,
          onToggleSidebar: () => undefined,
          activeModelId: "gpt-6.1-terra",
          activeModel: null,
          onToggleModelPalette: () => undefined,
          splitOpen: false,
          hasReadyArtifact: false,
          onToggleSplit: () => undefined,
          config: null,
          resolvedTheme: "light",
          onToggleQuickTheme: () => undefined,
          pendingApprovalCount: 0,
          gatewayConnected: true,
          account: lowAccount,
        }),
      ),
    );
    assert.ok(lowNav.includes('data-balance-state="balance_low"'));
    assert.ok(lowNav.includes('data-testid="topnav-top-up"'));
    assert.ok(lowNav.includes("0.42"));

    const homeSignedOut = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        { initialLocale: locale },
        React.createElement(mod.WorkspaceHomeActions, {
          conversationId: "conv-home",
          bound: false,
          account: stubNoexpAccount({
            status: { ...SAMPLE_STATUS_SIGNED_IN, signedIn: false, hasApiKey: false },
          }),
          config: null,
          activeSkill: null,
          onSaveConfig: async () => true,
          onApplySkill: () => undefined,
          onFiles: () => undefined,
          onBrowser: () => undefined,
          onComputer: () => undefined,
          onWorkflow: () => undefined,
          onOpenDiagnostics: () => undefined,
          onOpenSettings: () => undefined,
          showToast: () => undefined,
        }),
      ),
    );
    assert.ok(homeSignedOut.includes('data-account-state="signed_out"'));
    assert.ok(homeSignedOut.includes('data-testid="home-sign-in-btn"'));
    assert.ok(homeSignedOut.includes('data-testid="home-manual-key-disclosure"'));
    assert.ok(homeSignedOut.includes('data-testid="home-readiness-strip"'));
    for (const cardId of ["files", "browser", "computer", "workflow"]) {
      assert.ok(homeSignedOut.includes(`data-home-start="${cardId}"`), `${locale} home card ${cardId}`);
    }
  }
});

test("[PROP-GTM-READINESS] deriveCapabilityReadiness maps live probes accurately and never fakes ready", () => {
  const emptyItems = mod.deriveCapabilityReadiness({ diagnose: null, computer: null, workspace: null });
  assert.deepEqual(
    emptyItems.map((i) => [i.id, i.state]),
    [["ego", "missing"], ["computer", "missing"], ["ssh", "missing"], ["git", "missing"]],
  );

  const permDeniedComputer = mod.deriveCapabilityReadiness({
    diagnose: {
      overall: "degraded",
      items: [
        { subsystem: "browser", status: "error", message: "onboarding permission denied", errorCode: "BRW-051" },
        { subsystem: "ssh", status: "ok", message: "OpenSSH_9.8p1", errorCode: null },
      ],
    },
    computer: {
      available: false,
      binaryPath: "/usr/local/bin/cua-driver",
      version: "0.4.0",
      permissions: { accessibility: "denied", screenRecording: "granted", automation: "unknown" },
      detail: "Accessibility permission denied",
    },
    workspace: { rootPath: "/tmp/repo", isGitRepo: true, branch: "main", dirtyCount: 0, ahead: 0, behind: 0 },
  });
  assert.deepEqual(
    permDeniedComputer.map((i) => [i.id, i.state]),
    [["ego", "permission_required"], ["computer", "permission_required"], ["ssh", "ready"], ["git", "ready"]],
  );

  const probeStatusArb = fc.constantFrom("ok", "warn", "error");
  const permArb = fc.constantFrom("granted", "denied", "unknown");
  fc.assert(
    fc.property(
      fc.option(
        fc.record({
          egoStatus: probeStatusArb,
          egoPermErr: fc.boolean(),
          sshStatus: probeStatusArb,
        }),
        { nil: null },
      ),
      fc.option(
        fc.record({
          available: fc.boolean(),
          hasBin: fc.boolean(),
          accessibility: permArb,
          screenRecording: permArb,
          automation: permArb,
        }),
        { nil: null },
      ),
      fc.boolean(),
      (diagSpec, compSpec, hasWorkspace) => {
        const diagnose = diagSpec
          ? {
              overall: "ok",
              items: [
                {
                  subsystem: "browser",
                  status: diagSpec.egoStatus,
                  message: diagSpec.egoPermErr ? "EACCES permission denied" : "probe",
                  errorCode: diagSpec.egoPermErr ? "BRW-051" : null,
                },
                { subsystem: "ssh", status: diagSpec.sshStatus, message: "ssh", errorCode: null },
              ],
            }
          : null;
        const computer = compSpec
          ? {
              available: compSpec.available,
              binaryPath: compSpec.hasBin ? "/opt/cua-driver" : null,
              version: compSpec.hasBin ? "1.0.0" : null,
              permissions: {
                accessibility: compSpec.accessibility,
                screenRecording: compSpec.screenRecording,
                automation: compSpec.automation,
              },
              detail: "probe",
            }
          : null;
        const workspace = hasWorkspace
          ? { rootPath: "/workspace/project", isGitRepo: true, branch: "main", dirtyCount: 0, ahead: 0, behind: 0 }
          : null;
        const items = mod.deriveCapabilityReadiness({ diagnose, computer, workspace });
        assert.deepEqual(items.map((i) => i.id), ["ego", "computer", "ssh", "git"]);
        if (!diagSpec || diagSpec.egoStatus !== "ok") assert.notEqual(items[0].state, "ready");
        if (!compSpec || !compSpec.available) assert.notEqual(items[1].state, "ready");
        if (compSpec && (compSpec.accessibility === "denied" || compSpec.screenRecording === "denied" || compSpec.automation === "denied") && (compSpec.hasBin || compSpec.available)) {
          assert.equal(items[1].state, "permission_required");
        }
        if (!diagSpec || diagSpec.sshStatus !== "ok") assert.notEqual(items[2].state, "ready");
        assert.equal(items[3].state, hasWorkspace ? "ready" : "missing");
      },
    ),
    { numRuns: 150 },
  );
});

test("[PROP-STREAM-SLICE] StreamingBufferSlice preserves treeView/nodes/activePath === identity across arbitrary chunk frames", () => {
  fc.assert(
    fc.property(
      fc.array(
        fc.array(
          fc.record({
            kind: fc.constantFrom("content", "reasoning"),
            delta: fc.string({ minLength: 1, maxLength: 24 }),
          }),
          { minLength: 1, maxLength: 8 },
        ),
        { minLength: 1, maxLength: 10 },
      ),
      (frames) => {
        mod.useRunStore.getState().resetAll();
        mod.useStreamingBufferStore.getState().resetAll();

        const baseConv = {
          id: "conv-prop",
          title: "Prop",
          activeModel: "gpt-6.1-terra",
          skillId: null,
          rootMessageId: null,
          createdAt: "2026-12-04T00:00:00Z",
          updatedAt: "2026-12-04T00:00:00Z",
          tags: [],
        };
        let tree = mod.insertSendPlaceholderNodes(null, {
          conversation: baseConv,
          conversationId: "conv-prop",
          parentId: null,
          userMessageId: "u-prop",
          assistantMessageId: "a-prop",
          userContent: "Prompt",
          attachments: [],
          model: "gpt-6.1-terra",
        });
        const initialTree = tree;
        const initialNodes = tree.nodes;
        const initialPath = tree.activePath;

        let setTreeCalls = 0;
        const frameCbs = [];
        const coordinator = mod.createRunStreamCoordinator({
          getCurrentTree: () => tree,
          setTreeView: (updater) => {
            setTreeCalls += 1;
            tree = typeof updater === "function" ? updater(tree) : updater;
          },
          onSequenceGap: assert.fail,
          scheduleFrame: (cb) => {
            frameCbs.push(cb);
            return frameCbs.length;
          },
          cancelFrame: () => undefined,
        });

        mod.useRunStore.getState().onSendResponse({
          runId: "run-prop",
          conversationId: "conv-prop",
          assistantMessageId: "a-prop",
        });
        let seq = 1;
        coordinator.handlePhase({
          runId: "run-prop",
          conversationId: "conv-prop",
          messageId: "a-prop",
          phase: "streaming",
          detail: null,
          seq: seq++,
          terminal: false,
        });

        let expectedContent = "";
        let expectedReasoning = "";
        for (const frame of frames) {
          for (const item of frame) {
            if (item.kind === "content") {
              expectedContent += item.delta;
              coordinator.handleDelta({
                runId: "run-prop",
                conversationId: "conv-prop",
                messageId: "a-prop",
                delta: item.delta,
                seq: seq++,
              });
            } else {
              expectedReasoning += item.delta;
              coordinator.handleReasoning({
                runId: "run-prop",
                conversationId: "conv-prop",
                messageId: "a-prop",
                delta: item.delta,
                seq: seq++,
              });
            }
          }
          while (frameCbs.length > 0) frameCbs.shift()(16);
          assert.equal(setTreeCalls, 0, "setTreeView must NOT be called during streaming frames");
          assert.equal(tree, initialTree);
          assert.equal(tree.nodes, initialNodes);
          assert.equal(tree.activePath, initialPath);
          const slice = mod.useStreamingBufferStore.getState().byMessageId["a-prop"];
          assert.equal(slice?.content ?? "", expectedContent);
          assert.equal(slice?.reasoning ?? "", expectedReasoning);
        }

        coordinator.handleDone({
          runId: "run-prop",
          conversationId: "conv-prop",
          messageId: "a-prop",
          usage: null,
          budget: tree.budget,
          reasoningDurationMs: 120,
          groundingWarnings: [],
          seq: seq++,
          terminal: true,
        });
        assert.equal(setTreeCalls, 1, "exactly 1 setTreeView commit at terminal handleDone");
        assert.equal(tree.nodes["a-prop"].content, expectedContent);
        assert.equal(tree.nodes["a-prop"].reasoning, expectedReasoning || null);
        assert.equal(mod.useStreamingBufferStore.getState().byMessageId["a-prop"], undefined);
        coordinator.dispose();
      },
    ),
    { numRuns: 100 },
  );
});

test("[PROP-STREAM-FENCE] incremental createStreamingBlockScanner matches full splitStreamingBlocks for all chunk split boundaries and rollbacks", () => {
  const segmentArb = fc.oneof(
    fc.stringMatching(/^[A-Za-z0-9 _.,:;!?()-]{0,40}$/),
    fc.constantFrom(
      "```ts\nconst x = 1;\n```",
      "````md\n```nested\ninner\n```\n````",
      "~~~python\ndef f():\n  return 42\n~~~",
      "```json\n{\"ok\":true}\n```",
      "```invalid`info\nnot a fence",
      "```bash\necho unclosed",
      "~~~rust\nfn tail() {",
      "```",
      "~~~   ",
      "",
    ),
  );

  fc.assert(
    fc.property(
      fc.array(segmentArb, { minLength: 1, maxLength: 14 }),
      fc.array(fc.integer({ min: 1, max: 25 }), { minLength: 1, maxLength: 40 }),
      (segments, stepSizes) => {
        const doc = segments.join("\n");
        const scanner = mod.createStreamingBlockScanner();
        let cursor = 0;
        let idx = 0;
        while (cursor < doc.length) {
          const step = stepSizes[idx % stepSizes.length];
          idx += 1;
          cursor = Math.min(doc.length, cursor + step);
          const prefix = doc.slice(0, cursor);
          const incremental = scanner.push(prefix);
          const full = mod.splitStreamingBlocks(prefix);
          assert.deepEqual(incremental, full, `mismatch at prefix length ${cursor}/${doc.length}`);
        }
        if (doc.length > 4) {
          const rolledBack = doc.slice(0, Math.floor(doc.length / 2));
          assert.deepEqual(scanner.push(rolledBack), mod.splitStreamingBlocks(rolledBack));
        }
      },
    ),
    { numRuns: 200 },
  );
});
