// GC-01: group chat mode resolution and the members bar render from real store state.
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("group-chat-ui");
const ui = await bundleHarness(outDir, "group-chat-ui", [
  'export { GroupMembersBar } from "@/features/chat/GroupMembersBar";',
  'export { ChatMessageItem } from "@/features/chat/ChatMessageItem";',
  'export { useGroupStore, mentionedBots, resolveGroupMode, groupState } from "@/features/chat/groupStore";',
  'export { I18nProvider } from "@/core/i18n";',
], { liveZustand: true });
test.after(() => rm(outDir, { recursive: true, force: true }));

const bots = [
  { id: "a", name: "Astra", modelId: "gpt-6.2-astra", role: null, reasoningEffort: "default" },
  { id: "l", name: "Luna", modelId: "gpt-6-luna", role: "reviewer", reasoningEffort: "high" },
];

function render(element, locale = "en") {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, { initialLocale: locale }, element));
}

test("named members decide the mode in the order written; otherwise the chosen mode applies", () => {
  assert.deepEqual(ui.mentionedBots("@luna check, then @Astra", bots), ["l", "a"]);
  assert.deepEqual(ui.mentionedBots("email me@astra.dev and @Lunatic", bots), [], "only whole names after a space count");
  const base = { bots, loaded: true, mode: "round_robin", moderatorId: null, activeRoundId: null, lastRound: null };
  assert.deepEqual(ui.resolveGroupMode("@Luna go", base), { mode: "mention", bots: ["l"] });
  assert.deepEqual(ui.resolveGroupMode("everyone", { ...base, mode: "parallel" }), { mode: "parallel" });
  assert.deepEqual(ui.resolveGroupMode("decide", { ...base, mode: "moderator", moderatorId: "l" }), { mode: "moderator", moderator: "l" });
  assert.deepEqual(ui.resolveGroupMode("decide", { ...base, mode: "moderator", moderatorId: "gone" }), { mode: "moderator", moderator: "a" });
  // GC-02: a new group defaults to the moderator choosing, led by the first member.
  const fresh = { ...ui.groupState("never-opened"), bots, loaded: true };
  assert.equal(fresh.mode, "moderator");
  assert.deepEqual(ui.resolveGroupMode("who should do this?", fresh), { mode: "moderator", moderator: "a" });
});

test("the bar shows members, each member's end state and why the round stopped, in all three languages", () => {
  const store = ui.useGroupStore.getState();
  store.patch("c1", { bots, loaded: true, mode: "moderator", moderatorId: "l" });
  store.finishRound({
    roundId: "r1", conversationId: "c1",
    stop: { kind: "moderator_error", message: "Moderator reply was not JSON" },
    notices: [{ kind: "memory_not_saved", botId: "l", code: "STO-001" }],
    turns: [
      { botId: "a", end: { kind: "failed", code: "NET-011", message: "gpt-6.2-astra was absent" } },
      { botId: "l", end: { kind: "completed" }, usage: { promptTokens: 1, completionTokens: 1, totalTokens: 2, costUsd: null } },
    ],
  });
  const html = render(React.createElement(ui.GroupMembersBar, { conversationId: "c1", models: [] }));
  assert.match(html, /data-testid="group-member-a"[^]*?Astra[^]*?gpt-6\.2-astra[^]*?failed \(NET-011\)/);
  assert.match(html, /data-testid="group-member-l"[^]*?Luna[^]*?done/);
  assert.match(html, /The moderator&#x27;s reply couldn&#x27;t be used: Moderator reply was not JSON/);
  assert.match(html, /Astra: gpt-6\.2-astra was absent/);
  assert.match(html, /Luna: memory was not saved \(STO-001\)/);
  assert.match(html, /<option value="l" selected="">Luna<\/option>/, "the chosen moderator is selected");
  const zh = render(React.createElement(ui.GroupMembersBar, { conversationId: "c1", models: [] }), "zh-CN");
  assert.match(zh, /主持人的回复无法使用/);
  assert.match(zh, /Luna：记忆未保存（STO-001）/);
  store.patch("c1", { mode: "parallel" });
  assert.match(render(React.createElement(ui.GroupMembersBar, { conversationId: "c1", models: [] })), /members can only read/);
  store.patch("c1", { mode: "moderator" });
  assert.match(render(React.createElement(ui.GroupMembersBar, { conversationId: "c1", models: [] }), "zh-TW"), /主持人的回覆無法使用/);

  store.patch("c1", { activeRoundId: "r2" });
  assert.match(render(React.createElement(ui.GroupMembersBar, { conversationId: "c1", models: [] })), /Members are answering/);
  store.patch("empty", { bots: [], loaded: true });
  assert.equal(render(React.createElement(ui.GroupMembersBar, { conversationId: "empty", models: [] })), "", "a conversation without members keeps its usual layout");
  store.patch("empty", { editing: true });
  const models = [{ id: "gpt-6-luna", name: "gpt-6-luna", provider: "", tags: [], contextWindow: null, inputPricePer1k: null, outputPricePer1k: null, billingMultiplier: null, isEstimated: true, supportedEfforts: [] }];
  const editor = render(React.createElement(ui.GroupMembersBar, { conversationId: "empty", models }));
  assert.match(editor, /aria-label="Member name"/);
  assert.match(editor, />Save members</);
  assert.match(editor, /aria-label="Memory palace"[^>]*>[^]*?<option value="" selected="">New palace for this member<\/option>/);
  const unsynced = render(React.createElement(ui.GroupMembersBar, { conversationId: "empty", models: [] }));
  assert.match(unsynced, /Sync models in Settings/);
});

test("a member's reply is labelled with its name and model", () => {
  const msg = { id: "m1", conversationId: "c1", parentId: "u1", childrenIds: [], activeChildId: null, role: "assistant",
    model: "gpt-6-luna", botId: "l", content: "Luna here", reasoning: null, mutedFromContext: false, tokenCount: 3,
    attachments: [], tokenUsage: null, createdAt: "2026-12-02T00:00:00Z" };
  const props = { msg, parentId: "u1", siblings: [], siblingIndex: 0, hasSiblings: false, branchDir: undefined,
    isStreamingThis: false, harnessPhase: "completed", onSwitchBranch() {}, onRetryWithModel() {}, onToggleMute() {},
    onPreviewArtifact() {}, onMeasureHeight() {} };
  assert.match(render(React.createElement(ui.ChatMessageItem, { ...props, botName: "Luna" })), />Luna · gpt-6-luna</);
  assert.match(render(React.createElement(ui.ChatMessageItem, props)), />Former member · gpt-6-luna</);
  const member = render(React.createElement(ui.ChatMessageItem, { ...props, botName: "Luna" }));
  assert.doesNotMatch(member, />Retry</, "a member reply has no single-assistant retry");
  assert.match(render(React.createElement(ui.ChatMessageItem, { ...props, msg: { ...msg, botId: null, model: "gpt-6.1-terra" } })), />Retry</);
  const silent = render(React.createElement(ui.ChatMessageItem, { ...props, botName: "Luna", msg: { ...msg, content: "" } }));
  assert.match(silent, /No reply from this member\. The round result above says why\./);
});
