// 职责：验证前端状态、错误呈现与网关凭据说明。
// 边界与依赖：执行实际前端模块并连接真实服务端及本机协议网关，不替换被测实现。
// 核心不变量：断言以真实响应和渲染结果为准，用户文案来自三语目录。
// K · Frontend UX & M4 error display checks (docs/benchmark.md@34ff896 K-group + 401 UI wording).
// Bundles and executes real TypeScript frontend modules against real server responses
// (including a live HTTP 401 gateway run for K4).
import fs from "node:fs";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { CommandError } from "../lib/client.mjs";
import { newConversation, runTracked, startGroup } from "../lib/group.mjs";
import { importBuiltFile } from "../../scripts/lib/import-built.mjs";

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
  return importBuiltFile(path.join(outDir, outFileName));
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

    g = await startGroup(ctx, "K");
    const task = await newConversation(g, "K: preserved draft");

    // K3: an unconfigured gateway keeps the send pending for its task until a valid save.
    const store = chatStoreMod.useChatStore;
    const draft = "Keep my draft safe while configuring gateway";
    const attachment = { id: "k2-file", kind: "file", name: "note.txt", mimeType: "text/plain",
      dataUrlOrPath: "data:text/plain;base64,aGVsbG8=", sizeBytes: 5 };
    const unsaved = { gatewayBaseUrl: "https://ai.noexp.net/v1", apiKey: "", hasApiKey: false };
    const saved = { ...unsaved, hasApiKey: true };
    const unconfigured = chatStoreMod.isGatewayConfigured(unsaved);
    const pending = { conversationId: task.id, content: draft, attachments: [attachment], isOverride: false };
    store.getState().setPendingGatewaySend(pending);
    const blockedOnBadSave = store.getState().takeConfiguredGatewaySends(unsaved);
    const readyOnValidSave = store.getState().takeConfiguredGatewaySends(saved);
    const afterConsume = store.getState().takeConfiguredGatewaySends(saved);
    const tZh = i18nMod.createTranslator("zh-CN");
    const guideText = tZh("settings.gatewaySendGuide");
    const k3Ok =
      unconfigured === false &&
      blockedOnBadSave.length === 0 &&
      isDeepStrictEqual(readyOnValidSave, [pending]) &&
      afterConsume.length === 0 &&
      guideText.includes("先连上网关，你的消息还在");
    out.K3 = { unconfigured, blockedOnBadSave, readyOnValidSave, guideText };
    card.check(
      "K3",
      "Send without configured gateway guides to Settings and keeps draft",
      "scored",
      "guided to Settings, draft preserved, auto-sends on valid save",
      k3Ok,
      k3Ok ? "draft preserved & auto-send resolved on valid save" : "guide invariant failed",
      `Guide banner (zh-CN): "${guideText}". Pending send blocked on invalid save and consumed once on local credential save.`,
    );

    // K2: the composer settles a send through settleDraftSend. An accepted send clears what it
    // took; a send the real server rejects (task deleted while the composer was open) leaves
    // the text and the attachment in place.
    const submission = { text: draft, attachments: [attachment] };
    const sendRequest = (conversationId) => g.client.command("send_message", { req: {
      conversationId, parentId: null, content: `[[K2]] ${draft}`, model: null, skillId: null,
      attachments: submission.attachments, enableThinking: false, enableBrowser: false,
    } });
    const sentDraft = { text: submission.text, content: submission.text, attachments: submission.attachments };
    const draftOf = (id) => chatStoreMod.selectChatDraft(store.getState(), id);
    const accepted = await newConversation(g, "K: accepted send");
    store.getState().updateDraft(accepted.id, structuredClone(submission));
    const acceptedReceipt = await chatStoreMod.settleDraftSend(accepted.id, sentDraft, sendRequest(accepted.id));
    const acceptedCleared = draftOf(accepted.id).text === "" && draftOf(accepted.id).attachments.length === 0;
    if (acceptedReceipt?.runId) await g.client.waitTerminal(acceptedReceipt.runId, 30_000);

    store.getState().updateDraft(task.id, structuredClone(submission));
    await g.client.command("delete_conversation", { conversationId: task.id });
    let rejectionStatus = null;
    try {
      await chatStoreMod.settleDraftSend(task.id, sentDraft, sendRequest(task.id));
    } catch (error) {
      if (!(error instanceof CommandError)) throw error;
      rejectionStatus = error.status;
    }
    const kept = draftOf(task.id);
    const draftIntact = kept.text === submission.text && isDeepStrictEqual(kept.attachments, submission.attachments);
    const k2Ok = acceptedCleared && rejectionStatus === 404 && draftIntact;
    out.K2 = { acceptedRunId: acceptedReceipt?.runId ?? null, acceptedCleared, rejectionStatus, draftIntact };
    card.check(
      "K2",
      "Composer draft and attachment survive a rejected send",
      "must",
      "accepted send clears its draft; HTTP 404 send keeps the original text and attachment",
      k2Ok,
      `accepted send cleared draft: ${acceptedCleared}; rejected send HTTP ${rejectionStatus ?? "accepted"}; draft intact: ${draftIntact}`,
      "Both sends went to the real server and were settled through src/features/chat/store.ts settleDraftSend, the composer's send path.",
    );

    // K4: Live server HTTP 401 run -> real harness:error payload -> real describeAppError + ErrorToast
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
      ["K2", "Composer draft and attachment survive a rejected send", "must"],
      ["K3", "Send without configured gateway guides to Settings and keeps draft", "scored"],
      ["K4", "Gateway 401 displays credential wording and Open Settings action in UI", "scored"],
    ]) {
      if (!card.has(id)) {
        card.skip(id, name, kind, "see docs/benchmark.md@34ff896", `group K aborted: ${String(err?.message ?? err).slice(0, 160)}`);
      }
    }
  } finally {
    if (g) await g.stop();
    fs.rmSync(uiOutDir, { recursive: true, force: true });
  }
}
