import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { createElement, Fragment } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

test("[SIDE-01] parent and side render owned drafts, receipt boundary and explicit return on the completed side reply", async () => {
  const { ChatWorkspace, useChatStore, insertSendPlaceholderNodes, I18nProvider } = await bundleHarness(
    scratchDir("side-ui"), "side-components", [
      'export { ChatWorkspace } from "@/app/ChatWorkspace";',
      'export { useChatStore } from "@/features/chat/store";',
      'export { insertSendPlaceholderNodes } from "@/app/runStreamBuffer";',
      'export { I18nProvider } from "@/core/i18n";',
    ], { liveZustand: true });
  const store = useChatStore.getState();
  const createTree = (id, inherited) => {
    const conversation = {
      id, createdAt: "2026-01-01T12:00:00Z", title: id, permissionMode: "plan",
      parentConversationId: inherited ? "parent" : null, contextEndMessageId: inherited ? "ref-side" : null,
    };
    let view = null;
    const add = (parentId, userMessageId, assistantMessageId, content) => {
      view = insertSendPlaceholderNodes(view, {
        conversation, conversationId: id, parentId, userMessageId, assistantMessageId,
        userContent: content, attachments: [], model: "gpt-6.1-terra",
      });
      const message = { ...view.nodes[assistantMessageId], content: assistantMessageId };
      view = { ...view, nodes: { ...view.nodes, [message.id]: message },
        activePath: view.activePath.map((node) => node.id === message.id ? message : node) };
    };
    add(null, "question-" + id, "ref-" + id, "Original context");
    if (inherited) add("ref-side", "follow-up", "chosen-answer", "Follow-up");
    return view;
  };
  store.updateTree(createTree("parent", false), "parent");
  store.updateTree(createTree("side", true), "side");
  store.updateDraft("parent", { text: "Parent unsent" });
  store.updateDraft("side", { text: "Side unsent" });
  const props = {
    actions: {}, config: null, presets: [], spaces: [], gatewayConnected: true, gatewayHostLabel: "",
    dismissPopovers: false, usage: null, approvals: [], groundingWarningsByMessage: {},
  };
  const html = renderToStaticMarkup(createElement(I18nProvider, { initialLocale: "en" },
    createElement(Fragment, null,
      createElement(ChatWorkspace, { ...props, conversationId: "parent" }),
      createElement(ChatWorkspace, { ...props, conversationId: "side", onReturnToParent: () => {} }))));
  assert.deepEqual([...html.matchAll(/<textarea\b[^>]*>([^<]*)<\/textarea>/g)].map((m) => m[1]), ["Parent unsent", "Side unsent"]);
  assert.equal((html.match(/Shared context ends here/g) ?? []).length, 1);
  assert.equal((html.match(/Send to main chat/g) ?? []).length, 1);
  assert.ok(html.indexOf("chosen-answer") < html.indexOf("Send to main chat"));
  const current = useChatStore.getState().trees.side;
  const forkUser = current.activePath[0];
  const sibling = { ...current.nodes["ref-side"], id: "new-side-sibling", content: "Earlier side answer" };
  store.updateTree({ ...current, nodes: { ...current.nodes, [sibling.id]: sibling },
    activePath: [forkUser, sibling] }, "side");
  const alternate = renderToStaticMarkup(createElement(I18nProvider, { initialLocale: "en" },
    createElement(ChatWorkspace, { ...props, conversationId: "side", onReturnToParent: () => {} })));
  assert.equal((alternate.match(/Shared context ends here/g) ?? []).length, 1);
  assert.equal((alternate.match(/Send to main chat/g) ?? []).length, 1);
  assert.ok(alternate.indexOf("Shared context ends here") < alternate.indexOf("Earlier side answer"));
  const emptyRef = { ...current.nodes["ref-side"], content: "" };
  store.updateTree({ ...current, nodes: { ...current.nodes, [emptyRef.id]: emptyRef },
    activePath: current.activePath.map((node) => node.id === emptyRef.id ? emptyRef : node) }, "side");
  const pendingSnapshot = renderToStaticMarkup(createElement(I18nProvider, { initialLocale: "en" },
    createElement(ChatWorkspace, { ...props, conversationId: "side", onReturnToParent: () => {} })));
  assert.match(pendingSnapshot, /No reply had arrived when this side chat opened/);
  assert.doesNotMatch(pendingSnapshot, /No response received/);
  store.retainTrees(["parent"]);
  assert.equal(useChatStore.getState().trees.side, undefined);
  assert.equal(useChatStore.getState().drafts.side.text, "Side unsent");
});
