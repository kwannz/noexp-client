import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("card3-lightweight-render");

const DELEGATE_BLOCK = [
  "Here is a closed code block:",
  "```ts",
  "export const answer = 42;",
  "```",
  "And a delegation payload:",
  "```json",
  JSON.stringify({
    kind: "delegate_result",
    runId: "sub-run-99",
    role: "researcher",
    summary: "Found root cause in scheduler",
    evidenceIds: ["ref_abc123"],
  }),
  "```",
  "```python",
  "def still_streaming():",
].join("\n");

test("[Card 3.7] splitStreamingBlocks parses closed fenced code blocks and keeps unclosed fence as plain text", async () => {
  const { splitStreamingBlocks } = await bundleAndImport(
    OUT_DIR,
    "src/features/chat/StreamingMessage.tsx",
    "streamingMessage.mjs",
  );

  const blocks = splitStreamingBlocks(DELEGATE_BLOCK);
  const codeBlocks = blocks.filter((b) => b.kind === "code");
  const textBlocks = blocks.filter((b) => b.kind === "text");

  assert.equal(codeBlocks.length, 2, "only the 2 already-closed fenced code blocks should render as code");
  assert.equal(codeBlocks[0].language, "ts");
  assert.equal(codeBlocks[0].code, "export const answer = 42;");
  assert.equal(codeBlocks[1].language, "json");

  const trailingText = textBlocks[textBlocks.length - 1]?.text ?? "";
  assert.match(
    trailingText,
    /def still_streaming\(\):/,
    "unclosed trailing fence must remain plain text until closed",
  );
});

test("[Card 3.7] ChatMessageItem skips delegation-card parsing while streaming and switches to full Markdown + DelegateCard on completion", async () => {
  const mod = await bundleHarness(
    OUT_DIR,
    "chat-message-item-streaming",
    [
      `export { ChatMessageItem } from "@/features/chat/ChatMessageItem";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  const msg = {
    id: "msg-stream-1",
    conversationId: "conv-1",
    parentId: "user-1",
    childrenIds: [],
    activeChildId: null,
    role: "assistant",
    model: "claude-sonnet-4-5",
    content: [
      "Working on analysis...",
      "",
      "```json",
      JSON.stringify({
        role: "builder",
        status: "completed",
        run_id: "sub-run-1",
        conclusion: "Built streaming patch",
        evidence: [{ ref_id: "ref_1", label: "patch.diff" }],
      }),
      "```",
      "",
      "```ts",
      "const x = 1;",
      "```",
      "",
      "```bash",
      "echo incomplete",
    ].join("\n"),
    reasoning: null,
    reasoningDurationMs: null,
    mutedFromContext: false,
    tokenCount: 0,
    attachments: [],
    tokenUsage: null,
    createdAt: "2026-12-01T00:00:00Z",
  };

  const baseProps = {
    msg,
    parentId: "user-1",
    siblings: ["msg-stream-1"],
    siblingIndex: 0,
    hasSiblings: false,
    branchDir: undefined,
    harnessPhase: "streaming",
    isRetryOpen: false,
    models: [],
    onSwitchBranch: () => {},
    onRetryWithModel: () => {},
    onRetryOpenChange: () => {},
    onForkFromMessage: () => {},
    onToggleMute: () => {},
    onPreviewArtifact: () => {},
    onMeasureHeight: () => {},
  };

  // 1) Active streaming mode: lightweight StreamingMessage, closed code block rendered, NO DelegateCard parsed yet
  const streamingHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      null,
      React.createElement(mod.ChatMessageItem, {
        ...baseProps,
        isStreamingThis: true,
      }),
    ),
  );

  assert.match(
    streamingHtml,
    /data-render-mode="streaming"/,
    "active streaming message must render in lightweight streaming mode",
  );
  assert.match(
    streamingHtml,
    /data-streaming-block="code"[^>]*data-language="ts"/,
    "closed fenced code block must render cleanly during streaming",
  );
  assert.doesNotMatch(
    streamingHtml,
    /lucide-hammer/,
    "delegation card UI must not be parsed/mounted while streaming",
  );

  // 2) Completed mode: switches seamlessly to full Markdown + DelegateCard render
  const completedHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      null,
      React.createElement(mod.ChatMessageItem, {
        ...baseProps,
        isStreamingThis: false,
        harnessPhase: "idle",
      }),
    ),
  );

  assert.doesNotMatch(
    completedHtml,
    /data-render-mode="streaming"/,
    "completed message must switch out of lightweight streaming mode into full Markdown",
  );
  assert.match(
    completedHtml,
    /lucide-hammer/,
    "completed message must parse and mount DelegateCard",
  );
  assert.match(
    completedHtml,
    /Built streaming patch/,
    "completed message must render DelegateCard conclusion",
  );
});

test("[Card 3.7] auto-follow scroll controller mutates DOM scroll directly with zero React state updates until user scrolls up", async () => {
  const { createAutoFollowScrollController } = await bundleAndImport(
    OUT_DIR,
    "src/features/chat/autoFollowScroll.ts",
    "autoFollowScroll.mjs",
  );

  let autoFollowChanges = 0;
  let scrollTopChanges = 0;
  let lastAutoFollow = true;
  let lastScrollTop = 0;

  const ctrl = createAutoFollowScrollController({
    onAutoFollowChange: (next) => {
      autoFollowChanges += 1;
      lastAutoFollow = next;
    },
    onScrollTopChange: (nextTop) => {
      scrollTopChanges += 1;
      lastScrollTop = nextTop;
    },
  });

  // Simulated DOM scroll container growing over 50 streaming chunks
  const el = { scrollTop: 0, scrollHeight: 1000, clientHeight: 600 };

  for (let i = 1; i <= 50; i += 1) {
    el.scrollHeight = 1000 + i * 24;
    ctrl.followIfActive(el);
    // Browser fires scroll event after programmatic scrollTop assignment
    ctrl.handleScroll(el);
  }

  assert.equal(el.scrollTop, el.scrollHeight, "DOM scrollTop should track bottom directly");
  assert.equal(
    autoFollowChanges,
    0,
    "auto-following 50 chunks must trigger 0 autoFollow React state updates",
  );
  assert.equal(
    scrollTopChanges,
    0,
    "auto-following 50 chunks must trigger 0 scrollTop React state updates",
  );
  assert.equal(ctrl.isAutoFollowing(), true);

  // User scrolls up away from bottom -> pauses auto-follow immediately
  el.scrollTop = 400;
  ctrl.handleScroll(el);

  assert.equal(ctrl.isAutoFollowing(), false, "scrolling up must immediately pause auto-follow");
  assert.equal(autoFollowChanges, 1);
  assert.equal(lastAutoFollow, false);
  assert.equal(scrollTopChanges, 1);
  assert.equal(lastScrollTop, 400);

  // Subsequent streaming chunks must NOT pull scrollTop back down while paused
  el.scrollHeight += 300;
  ctrl.followIfActive(el);
  assert.equal(el.scrollTop, 400, "paused auto-follow must not fight user scroll position");

  // Clicking jump-to-latest resumes auto-follow and scrolls directly to bottom
  ctrl.jumpToLatest(el);
  assert.equal(ctrl.isAutoFollowing(), true);
  assert.equal(el.scrollTop, el.scrollHeight);
  assert.equal(lastAutoFollow, true);
});
