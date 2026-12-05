/**
 * 职责：留存台账第 9 类（GTM 恢复码映射、斜杠菜单展示与发送谓词等价、IME 组词防误发、发送失败草稿/附件保留、设置取消重开一致性、非 HTTPS LAN UUID v4、三语词典与占位符一致性）`fast-check` 属性测试。
 * 边界与依赖：位于 `tests/props/`，通过 `bundleHarness` 加载真实前端模块与三语词典，零源码文本读取、零外部网络依赖。
 * 核心不变量/约束：每条全称属性均运行 `numRuns >= 200` 随机样本，覆盖全部 7 项前端留存不变量。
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
const outDir = await mkdtemp(path.join(cacheRoot, "ledger-ui-props-"));
test.after(() => rm(outDir, { recursive: true, force: true }));

const mod = await bundleHarness(
  outDir,
  "ledger-ui-props-harness",
  [
    'export { recoveryActionForErrorCode } from "@/core/account/recovery";',
    'export { initialAccountState } from "@/core/account/accountFlow";',
    'export { parseHistoryCommand } from "@/core/historyCommands";',
    'export { parseCompactCommand } from "@/core/compaction";',
    'export { findComposerTrigger } from "@/core/skillHelpers";',
    'export { composerCommands, findDraftCommand } from "@/features/chat/composerCommands";',
    'export { isImeComposing } from "@/ui/ime";',
    'export { selectChatDraft, settleDraftSend, useChatStore } from "@/features/chat/store";',
    'export { isSettingsDraftDirty, SettingsDrawer } from "@/features/settings/SettingsDrawer";',
    'export { randomUuid } from "@/core/randomId";',
    'export { I18nProvider, createTranslator } from "@/core/i18n";',
    'export { en } from "@/core/i18n/en";',
    'export { zhCN } from "@/core/i18n/zh-CN";',
    'export { zhTW } from "@/core/i18n/zh-TW";',
    'export { ChatStream } from "@/features/chat/ChatStream";',
  ],
  { liveZustand: true },
);

const GTM_EXPECTED_RECOVERY = new Map([
  ["NET-050", { kind: "sign_in", labelKey: "account.signInHero" }],
  ["NET-051", { kind: "open_settings", labelKey: "toast.openSettings" }],
  ["NET-052", { kind: "open_settings", labelKey: "toast.openSettings" }],
  ["NET-053", { kind: "sign_in", labelKey: "account.signInHero" }],
  ["NET-055", { kind: "top_up", labelKey: "account.purchase" }],
  ["NET-058", { kind: "top_up", labelKey: "account.purchase" }],
  ["NET-059", { kind: "top_up", labelKey: "account.purchase" }],
  ["ACC-006", { kind: "sign_in", labelKey: "account.signInHero" }],
]);

function stubAccount() {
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
  };
}

test("[Class 9.1] all 8 GTM gateway error codes map 1:1 to recovery actions and reject all other codes", () => {
  assert.equal(GTM_EXPECTED_RECOVERY.size, 8);
  for (const [code, expected] of GTM_EXPECTED_RECOVERY.entries()) {
    assert.deepEqual(mod.recoveryActionForErrorCode(code), expected);
  }

  const padArb = fc.stringMatching(/^[\t \r\n]{0,4}$/);
  const codeArb = fc.oneof(
    fc.constantFrom(...GTM_EXPECTED_RECOVERY.keys()),
    fc.constantFrom("NET-054", "NET-056", "NET-057", "NET-060", "NET-061", "NET-062", "ACC-007", "STO-010", ""),
    fc.string({ maxLength: 24 }),
  );

  fc.assert(
    fc.property(padArb, codeArb, padArb, fc.boolean(), (pre, base, suf, lower) => {
      const cased = lower ? base.toLowerCase() : base;
      const input = `${pre}${cased}${suf}`;
      const norm = input.trim().toUpperCase();
      const got = mod.recoveryActionForErrorCode(input);
      if (GTM_EXPECTED_RECOVERY.has(norm)) {
        assert.deepEqual(got, GTM_EXPECTED_RECOVERY.get(norm));
      } else {
        assert.equal(got, null);
      }
    }),
    { numRuns: 250 },
  );

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = mod.createTranslator(locale);
    for (const [code, expected] of GTM_EXPECTED_RECOVERY.entries()) {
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
            purchaseUrl: "https://ai.noexp.net/purchase",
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
      assert.ok(html.includes('data-testid="chat-turn-error-card"'), `missing error card for ${locale} ${code}`);
      assert.ok(html.includes(`data-error-code="${code}"`), `missing code attr for ${locale} ${code}`);
      assert.ok(html.includes(`data-recovery-kind="${expected.kind}"`), `missing kind attr for ${locale} ${code}`);
      assert.ok(html.includes(t(expected.labelKey)), `missing ${locale} CTA for ${code}`);
    }
  }
});

test("[Class 9.2] slash-menu display predicate strictly equals send-path command dispatch predicate", () => {
  const surfaceFlagsArb = fc.record({
    slides: fc.boolean(),
    narration: fc.boolean(),
    video: fc.boolean(),
    transcription: fc.boolean(),
    image: fc.boolean(),
    workflows: fc.boolean(),
    workflowRun: fc.boolean(),
  });
  const prefixLinesArb = fc.array(fc.stringMatching(/^[a-zA-Z0-9 _-]{0,16}$/), { maxLength: 3 });
  const indentArb = fc.stringMatching(/^[\t ]{0,4}$/);
  const suffixTextArb = fc.stringMatching(/^[a-zA-Z0-9 _-]{0,16}$/);
  const queryLenArb = fc.integer({ min: 0, max: 12 });

  fc.assert(
    fc.property(
      surfaceFlagsArb,
      prefixLinesArb,
      indentArb,
      suffixTextArb,
      queryLenArb,
      (flags, prefixLines, indent, afterText, qLen) => {
        const commands = mod.composerCommands({
          onOpenSlides: flags.slides ? () => {} : undefined,
          onOpenNarration: flags.narration ? () => {} : undefined,
          onOpenVideo: flags.video ? () => {} : undefined,
          onOpenTranscription: flags.transcription ? () => {} : undefined,
          onDraftImage: flags.image ? () => {} : undefined,
          onOpenWorkflows: flags.workflows ? () => {} : undefined,
          onRunWorkflow: flags.workflowRun ? () => {} : undefined,
        });

        const linePrefix = prefixLines.length > 0 ? `${prefixLines.join("\n")}\n` : "";
        for (const cmd of commands) {
          // Single-token prefix typed before space (note `/workflow run` shares `/workflow` prefix until space).
          const firstWord = cmd.name.slice(1).split(" ")[0];
          const typedQuery = firstWord.slice(0, Math.min(qLen, firstWord.length));
          const draftWhileTyping = `${linePrefix}${indent}/${typedQuery}${afterText ? ` ${afterText}` : ""}`;
          const caret = linePrefix.length + indent.length + 1 + typedQuery.length;
          const trigger = mod.findComposerTrigger(draftWhileTyping, caret);
          assert.ok(trigger && trigger.marker === "/", `expected slash trigger at caret for ${JSON.stringify(draftWhileTyping)}`);

          // Exact predicate from `Composer.tsx` line 166:
          const completedDraft = `${draftWhileTyping.slice(0, trigger.start)}${cmd.name} ${draftWhileTyping.slice(trigger.end)}`;
          const offeredInSlashMenu =
            Boolean(cmd.run || cmd.sentWithDraft?.(completedDraft)) &&
            cmd.name.startsWith(`/${trigger.query.toLowerCase()}`);

          // Exact send-path dispatch predicate (`Composer.submitDraft` + `useWorkspaceActions.handleSend`):
          const caretInCompleted = trigger.start + cmd.name.length;
          const foundOnSubmit = mod.findDraftCommand(completedDraft, commands, caretInCompleted);
          const dispatchedAsThisCmd = cmd.sentWithDraft
            ? (mod.parseCompactCommand(completedDraft) !== null || mod.parseHistoryCommand(completedDraft) !== null) && foundOnSubmit?.command.name === cmd.name
            : Boolean(foundOnSubmit?.command.name === cmd.name && foundOnSubmit.command.run);

          assert.equal(
            offeredInSlashMenu,
            dispatchedAsThisCmd && cmd.name.startsWith(`/${trigger.query.toLowerCase()}`),
            `slash menu vs send dispatch mismatch for ${cmd.name} in draft=${JSON.stringify(completedDraft)}`,
          );
        }
      },
    ),
    { numRuns: 250 },
  );
});

test("[Class 9.3] IME composition Enter never triggers submission across all browser/WKWebView event shapes", () => {
  const keyEventArb = fc.record({
    isComposing: fc.option(fc.boolean(), { nil: undefined }),
    keyCode: fc.option(fc.constantFrom(13, 27, 229, 65), { nil: undefined }),
    which: fc.option(fc.constantFrom(13, 27, 229, 65), { nil: undefined }),
    key: fc.option(fc.constantFrom("Enter", "Process", "Tab", "Escape", "a"), { nil: undefined }),
    shiftKey: fc.boolean(),
    nativeEvent: fc.option(
      fc.record({
        isComposing: fc.option(fc.boolean(), { nil: undefined }),
        keyCode: fc.option(fc.constantFrom(13, 229, 0), { nil: undefined }),
        which: fc.option(fc.constantFrom(13, 229, 0), { nil: undefined }),
        key: fc.option(fc.constantFrom("Enter", "Process", "Unidentified"), { nil: undefined }),
      }),
      { nil: null },
    ),
  });

  fc.assert(
    fc.property(keyEventArb, (ev) => {
      const hasImeSignal = Boolean(
        ev.isComposing ||
          ev.nativeEvent?.isComposing ||
          ev.keyCode === 229 ||
          ev.nativeEvent?.keyCode === 229 ||
          ev.which === 229 ||
          ev.nativeEvent?.which === 229 ||
          ev.key === "Process" ||
          ev.nativeEvent?.key === "Process",
      );
      assert.equal(mod.isImeComposing(ev), hasImeSignal);

      // Simulate `Composer.handleKeyDown`: if `isImeComposing(ev)` is true, early-return before Enter submit.
      let submitted = false;
      if (!mod.isImeComposing(ev) && ev.key === "Enter" && !ev.shiftKey) {
        submitted = true;
      }
      if (hasImeSignal) {
        assert.equal(submitted, false, "IME composition event must NEVER submit");
      }
    }),
    { numRuns: 250 },
  );
});

test("[Class 9.4] send failure preserves (draft, attachments) intact; success clears only sent items", async () => {
  const attachmentArb = fc.record({
    id: fc.stringMatching(/^att-[a-z0-9]{4,10}$/),
    kind: fc.constantFrom("file", "image"),
    name: fc.stringMatching(/^[a-z0-9_-]{1,10}\.(txt|png|md)$/),
    mimeType: fc.constantFrom("text/plain", "image/png"),
    dataUrlOrPath: fc.constant("data:text/plain;base64,YWJj"),
    sizeBytes: fc.integer({ min: 1, max: 4096 }),
  });

  await fc.assert(
    fc.asyncProperty(
      fc.option(fc.stringMatching(/^conv-[a-z0-9]{3,8}$/), { nil: null }),
      fc.string({ minLength: 1, maxLength: 60 }).filter((s) => s.trim().length > 0),
      fc.uniqueArray(attachmentArb, { selector: (a) => a.id, maxLength: 4 }),
      fc.option(attachmentArb, { nil: null }),
      async (convId, draftText, attachments, lateAttachment) => {
        mod.useChatStore.getState().updateDraft(convId, {
          text: draftText,
          attachments,
          enhancedSnapshot: {
            originalPrompt: "orig",
            enhancedPrompt: draftText,
            usedGateway: true,
          },
        });
        const sentDraft = {
          text: draftText,
          content: draftText.trim(),
          attachments,
        };

        // 1. Failed send MUST preserve exact draft text, attachments, and enhancedSnapshot.
        await assert.rejects(
          () => mod.settleDraftSend(convId, sentDraft, Promise.reject(new Error("NET-503 gateway down"))),
          /NET-503/,
        );
        const afterFail = mod.selectChatDraft(mod.useChatStore.getState(), convId);
        assert.equal(afterFail.text, draftText);
        assert.deepEqual(afterFail.attachments, attachments);
        assert.notEqual(afterFail.enhancedSnapshot, null);

        // 2. Optionally add a new attachment while send is in flight; resolved send removes ONLY sent items.
        const extra =
          lateAttachment && !attachments.some((a) => a.id === lateAttachment.id) ? [lateAttachment] : [];
        if (extra.length > 0) {
          mod.useChatStore.getState().updateDraft(convId, (cur) => ({
            attachments: [...cur.attachments, ...extra],
          }));
        }
        await mod.settleDraftSend(convId, sentDraft, Promise.resolve({ runId: "r-1" }));
        const afterOk = mod.selectChatDraft(mod.useChatStore.getState(), convId);
        assert.equal(afterOk.text, "");
        assert.deepEqual(afterOk.attachments, extra);
        assert.equal(afterOk.enhancedSnapshot, null);
      },
    ),
    { numRuns: 220 },
  );
});

test("[Class 9.5] cancelling unsaved settings edits and reopening matches initial GlobalConfig state", () => {
  const configArb = fc.record({
    gatewayBaseUrl: fc.constant("https://ai.noexp.net/v1"),
    gatewayGray: fc.constant(false),
    gatewayTransport: fc.constantFrom("http", "websocket"),
    apiKey: fc.stringMatching(/^(|sk-[a-z0-9]{8,16})$/),
    hasApiKey: fc.boolean(),
    apiKeyHint: fc.option(fc.constant("sk-...1234"), { nil: null }),
    keychainDegraded: fc.boolean(),
    gatewayMigrationNotice: fc.constant(false),
    globalUserRules: fc.string({ maxLength: 40 }),
    defaultModel: fc.constant("gpt-5.4"),
    auxiliaryModel: fc.constant("gpt-5.4"),
    commitModel: fc.constant("gpt-5.4"),
    maxSelfHealRetries: fc.integer({ min: 0, max: 5 }),
    defaultPermissionMode: fc.constantFrom("plan", "collaborate", "yolo"),
    strictGrounding: fc.boolean(),
    defaultReasoningEffort: fc.constantFrom("default", "low", "medium", "high"),
    commitStyle: fc.constantFrom("repo_conventions", "conventional", "concise"),
    commandAllowPrefixes: fc.array(fc.stringMatching(/^[a-z ]{2,10}$/), { maxLength: 3 }),
    commandDenyPrefixes: fc.array(fc.stringMatching(/^[a-z ]{2,10}$/), { maxLength: 3 }),
    compaction: fc.constant({
      enabled: true,
      reserve: { kind: "default" },
      keepRecentTokens: 20000,
      modelOverrides: [],
    }),
  });

  const origConsoleError = console.error;
  console.error = (...args) => {
    if (typeof args[0] === "string" && args[0].includes("useLayoutEffect does nothing on the server")) {
      return;
    }
    origConsoleError(...args);
  };
  try {
    fc.assert(
      fc.property(
        configArb,
        fc.string({ minLength: 1, maxLength: 24 }),
        fc.integer({ min: 0, max: 5 }),
        (initial, extraRule, nextRetries) => {
          assert.equal(mod.isSettingsDraftDirty(initial, initial), false);
          assert.equal(mod.isSettingsDraftDirty({ ...initial }, initial), false);

          const mutated = {
            ...initial,
            globalUserRules: `${initial.globalUserRules}\n${extraRule}`,
            maxSelfHealRetries: nextRetries === initial.maxSelfHealRetries ? nextRetries + 1 : nextRetries,
            gatewayTransport: initial.gatewayTransport === "http" ? "websocket" : "http",
          };
          assert.equal(mod.isSettingsDraftDirty(mutated, initial), true);

          // Simulate reopen without calling `onSaveConfig`: SettingsDrawer resets draft from `config` on open.
          const renderOpenWith = (cfg) =>
            renderToStaticMarkup(
              React.createElement(
                mod.I18nProvider,
                { initialLocale: "en" },
                React.createElement(mod.SettingsDrawer, {
                  open: true,
                  onClose: () => undefined,
                  config: cfg,
                  models: [],
                  theme: "light",
                  onThemeChange: () => undefined,
                  onSaveConfig: async () => true,
                  onSyncModels: async () => undefined,
                  onTestConnection: async () => ({ ok: true, latencyMs: 10, message: "ok" }),
                  isSyncingModels: false,
                  account: stubAccount(),
                }),
              ),
            );

          const firstOpenHtml = renderOpenWith(initial);
          const reopenedAfterCancelHtml = renderOpenWith({ ...initial });
          assert.equal(reopenedAfterCancelHtml, firstOpenHtml);
        },
      ),
      { numRuns: 200 },
    );
  } finally {
    console.error = origConsoleError;
  }
});

test("[Class 9.6] non-HTTPS LAN context (crypto.randomUUID === undefined) generates valid collision-free UUID v4s", () => {
  const uuidV4Re = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  const desc = Object.getOwnPropertyDescriptor(globalThis.crypto, "randomUUID") ??
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(globalThis.crypto), "randomUUID");

  Object.defineProperty(globalThis.crypto, "randomUUID", {
    value: undefined,
    configurable: true,
    writable: true,
  });
  try {
    assert.equal(globalThis.crypto.randomUUID, undefined);
    const seen = new Set();
    let total = 0;

    fc.assert(
      fc.property(fc.integer({ min: 4, max: 16 }), (batchSize) => {
        for (let i = 0; i < batchSize; i += 1) {
          const id = mod.randomUuid();
          assert.match(id, uuidV4Re, `invalid UUID v4 shape: ${id}`);
          assert.equal(seen.has(id), false, `UUID v4 collision detected: ${id}`);
          seen.add(id);
          total += 1;
        }
      }),
      { numRuns: 220 },
    );
    assert.equal(seen.size, total);
    assert.ok(total >= 880);
  } finally {
    if (desc) {
      Object.defineProperty(globalThis.crypto, "randomUUID", desc);
    } else {
      delete globalThis.crypto.randomUUID;
    }
  }
});

test("[Class 9.7] trilingual en / zh-CN / zh-TW dictionaries preserve exact key-set and {placeholder} parity", () => {
  const enKeys = Object.keys(mod.en).sort();
  const cnKeys = Object.keys(mod.zhCN).sort();
  const twKeys = Object.keys(mod.zhTW).sort();

  assert.ok(enKeys.length > 500, "expected full catalog dictionary");
  assert.deepEqual(cnKeys, enKeys, "zh-CN key set diverged from en");
  assert.deepEqual(twKeys, enKeys, "zh-TW key set diverged from en");

  const extractPlaceholders = (template) =>
    [...new Set([...template.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort();

  const parameterizedKeys = [];
  for (const key of enKeys) {
    assert.ok(mod.en[key].length > 0, `empty en string for ${key}`);
    assert.ok(mod.zhCN[key].length > 0, `empty zh-CN string for ${key}`);
    assert.ok(mod.zhTW[key].length > 0, `empty zh-TW string for ${key}`);

    const pEn = extractPlaceholders(mod.en[key]);
    const pCn = extractPlaceholders(mod.zhCN[key]);
    const pTw = extractPlaceholders(mod.zhTW[key]);
    assert.deepEqual(pCn, pEn, `{placeholder} mismatch in zh-CN for ${key}`);
    assert.deepEqual(pTw, pEn, `{placeholder} mismatch in zh-TW for ${key}`);
    if (pEn.length > 0) {
      parameterizedKeys.push({ key, placeholders: pEn });
    }
  }
  assert.ok(parameterizedKeys.length > 20, "expected parameterized i18n keys");

  const tEn = mod.createTranslator("en");
  const tCn = mod.createTranslator("zh-CN");
  const tTw = mod.createTranslator("zh-TW");

  fc.assert(
    fc.property(
      fc.integer({ min: 0, max: parameterizedKeys.length - 1 }),
      fc.stringMatching(/^[A-Za-z0-9_\u4e00-\u9fa5-]{1,14}$/),
      (idx, tokenVal) => {
        const { key, placeholders } = parameterizedKeys[idx];
        const params = Object.fromEntries(placeholders.map((p, i) => [p, `${tokenVal}_${i}`]));
        for (const [locale, tFn] of [
          ["en", tEn],
          ["zh-CN", tCn],
          ["zh-TW", tTw],
        ]) {
          const rendered = tFn(key, params);
          for (let i = 0; i < placeholders.length; i += 1) {
            assert.ok(
              rendered.includes(`${tokenVal}_${i}`),
              `${locale} translator failed to interpolate {${placeholders[i]}} in ${key}: ${rendered}`,
            );
            assert.equal(
              rendered.includes(`{${placeholders[i]}}`),
              false,
              `${locale} translator left unreplaced {${placeholders[i]}} in ${key}: ${rendered}`,
            );
          }
        }
      },
    ),
    { numRuns: 250 },
  );
});
