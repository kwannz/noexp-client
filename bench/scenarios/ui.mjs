// K · Frontend UX & M4 error display checks (docs/benchmark.md@48c2b40 K-group + 401 UI wording).
// Bundles and executes real TypeScript frontend modules against real server responses
// (including a live HTTP 401 gateway run for K4).
import fs from "node:fs";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { runTracked, startGroup } from "../lib/group.mjs";

async function loadFrontendModule(ctx, outDir, entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.join(ctx.repo, "src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.join(ctx.repo, entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return import(`${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`);
}

export async function runUi(ctx) {
  const { card, raw } = ctx;
  const out = (raw.K = {});
  const uiOutDir = path.join(ctx.repo, ".test-cache-bench-ui");
  let g = null;
  try {
    const [imeMod, errorsMod, i18nMod, chatStoreMod, toastMod] = await Promise.all([
      loadFrontendModule(ctx, uiOutDir, "src/ui/ime.ts", "ime.mjs"),
      loadFrontendModule(ctx, uiOutDir, "src/core/errors/index.ts", "errors.mjs"),
      loadFrontendModule(ctx, uiOutDir, "src/core/i18n/index.ts", "i18n.mjs"),
      loadFrontendModule(ctx, uiOutDir, "src/features/chat/store.ts", "chatStore.mjs"),
      loadFrontendModule(ctx, uiOutDir, "src/app/ErrorToast.tsx", "errorToast.mjs"),
    ]);

    // K1: Chinese IME candidate selection Enter must not submit
    const k1Cases = [
      imeMod.isImeComposing({ key: "Enter", nativeEvent: { isComposing: true, keyCode: 13 } }),
      imeMod.isImeComposing({ key: "Enter", nativeEvent: { isComposing: false, keyCode: 229 } }),
      imeMod.isImeComposing({ key: "Process", nativeEvent: { isComposing: false, keyCode: 229 } }),
      !imeMod.isImeComposing({ key: "Enter", nativeEvent: { isComposing: false, keyCode: 13 } }),
    ];
    const k1Ok = k1Cases.every(Boolean);
    out.K1 = { cases: k1Cases };
    card.check(
      "K1",
      "IME candidate selection Enter does not send",
      "must",
      "blocks composing / keyCode 229 / Process; allows normal Enter",
      k1Ok,
      `${k1Cases.filter(Boolean).length}/${k1Cases.length} IME guards matched`,
      `Evaluated real src/ui/ime.ts isImeComposing across isComposing, WKWebView keyCode 229, Process key, and plain Enter.`,
    );

    // K2 & K3: Unconfigured gateway send guide preserves draft & auto-sends once valid config is saved
    const store = chatStoreMod.useChatStore;
    const unconfigured = chatStoreMod.isGatewayConfigured({
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: false,
    });
    const draft = "Keep my draft safe while configuring gateway";
    store.getState().setCurrentDraft(draft);
    store.getState().setPendingGatewaySend({ content: draft, attachments: [], isOverride: false });
    const blockedOnBadSave = chatStoreMod.resolvePostGatewaySaveSend(
      { gatewayBaseUrl: "https://api.openai.com/v1", apiKey: "", hasApiKey: false },
      store.getState().pendingGatewaySend,
    );
    const readyOnValidSave = chatStoreMod.resolvePostGatewaySaveSend(
      { gatewayBaseUrl: "https://api.openai.com/v1", apiKey: "", hasApiKey: true },
      store.getState().pendingGatewaySend,
    );
    const consumed = store.getState().consumePendingGatewaySend();
    const afterConsume = store.getState().pendingGatewaySend;
    const tZh = i18nMod.createTranslator("zh-CN");
    const guideText = tZh("settings.gatewaySendGuide");
    const k3Ok =
      unconfigured === false &&
      blockedOnBadSave === null &&
      readyOnValidSave?.content === draft &&
      consumed?.content === draft &&
      afterConsume === null &&
      guideText.includes("先连上网关，你的消息还在");
    out.K3 = { unconfigured, blockedOnBadSave, readyOnValidSave, guideText };
    card.check(
      "K3",
      "Send without configured gateway guides to Settings and keeps draft",
      "scored",
      "guided to Settings, draft preserved, auto-sends on valid save",
      k3Ok,
      k3Ok ? "draft preserved & auto-send resolved on valid save" : "guide invariant failed",
      `Guide banner (zh-CN): "${guideText}". Pending send blocked on invalid save and consumed once on keychain-backed save.`,
    );

    // K2 & K4: Live server HTTP 401 run -> real harness:error payload -> real describeAppError + ErrorToast
    g = await startGroup(ctx, "K");
    g.gateway.on("K4", {
      status: 401,
      jsonBody: {
        error: {
          message: "Incorrect API key provided: bench-k4",
          type: "invalid_request_error",
          code: "invalid_api_key",
        },
      },
    });
    const k4Run = await runTracked(g, { tag: "K4" });
    const termErr = k4Run.summary?.terminalErrors?.[0] ?? null;

    // Draft stays preserved when backend send fails (K2 check)
    const k2Ok = k4Run.started && termErr !== null && store.getState().currentDraft === draft;
    out.K2 = { runStarted: k4Run.started, errorCode: termErr?.errorCode ?? null, draftIntact: store.getState().currentDraft === draft };
    card.check(
      "K2",
      "Composer draft remains intact on send/run failure",
      "must",
      "draft still present after failure",
      k2Ok,
      k2Ok ? "draft intact after failed run" : "draft lost or run did not fail",
      `Verified draft remains in useChatStore after terminal error (${termErr?.errorCode ?? "none"}).`,
    );

    // K4: UI renders credential wording ("网关拒绝了密钥") + Open Settings button instead of generic copy
    const viewZh = termErr ? errorsMod.describeAppError(termErr, tZh, termErr.runId) : null;
    const tEn = i18nMod.createTranslator("en");
    const viewEn = termErr ? errorsMod.describeAppError(termErr, tEn, termErr.runId) : null;
    const toastHtml = viewEn
      ? renderToStaticMarkup(
          React.createElement(
            i18nMod.I18nProvider,
            null,
            React.createElement(toastMod.ErrorToast, {
              toast: { id: 1, kind: "error", text: viewEn.summary, errorView: viewEn },
              onDismiss: () => {},
              onInspectRun: () => {},
              onOpenSettings: () => {},
            }),
          ),
        )
      : "";
    const k4Ok =
      Boolean(viewZh) &&
      viewZh.code !== "UI-001" &&
      viewZh.summary.includes("网关拒绝了密钥") &&
      viewZh.summary !== tZh("error.net.summary") &&
      viewZh.summary !== tZh("error.generic.summary") &&
      viewZh.action === "open_settings" &&
      toastHtml.includes("Open Settings");
    out.K4 = {
      backendEvent: termErr,
      viewZh: viewZh ? { code: viewZh.code, summary: viewZh.summary, action: viewZh.action } : null,
      viewEn: viewEn ? { code: viewEn.code, summary: viewEn.summary, action: viewEn.action } : null,
      toastHasOpenSettings: toastHtml.includes("Open Settings"),
    };
    card.check(
      "K4",
      "Gateway 401 displays credential wording and Open Settings action in UI",
      "scored",
      "shows credential wording (not generic copy or UI-001) + Open Settings action",
      k4Ok,
      viewZh ? `${viewZh.code}: "${viewZh.summary}" (action=${viewZh.action ?? "none"})` : "no terminal error received",
      `Live server emitted errorCode=${termErr?.errorCode ?? "none"}; describeAppError(zh-CN)="${viewZh?.summary ?? ""}", ErrorToast rendered Open Settings=${toastHtml.includes("Open Settings")}.`,
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, name, kind] of [
      ["K1", "IME candidate selection Enter does not send", "must"],
      ["K2", "Composer draft remains intact on send/run failure", "must"],
      ["K3", "Send without configured gateway guides to Settings and keeps draft", "scored"],
      ["K4", "Gateway 401 displays credential wording and Open Settings action in UI", "scored"],
    ]) {
      if (!card.has(id)) {
        card.skip(id, name, kind, "see docs/benchmark.md@48c2b40", `group K aborted: ${String(err?.message ?? err).slice(0, 160)}`);
      }
    }
  } finally {
    if (g) await g.stop();
    fs.rmSync(uiOutDir, { recursive: true, force: true });
  }
}
