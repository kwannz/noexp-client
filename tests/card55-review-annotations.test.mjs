import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-card55-review");

test("R4 formatReviewAnnotationsMessage formats single-line and range annotations and caps quotes at 5 lines", async () => {
  try {
    const {
      formatReviewAnnotationsMessage,
      resolveEffectiveCheckpointId,
      MAX_QUOTED_ANNOTATION_LINES,
    } = await bundleAndImport(
      outDir,
      "src/features/review/types.ts",
      "review-types.mjs",
    );

    assert.equal(MAX_QUOTED_ANNOTATION_LINES, 5);

    const msg = formatReviewAnnotationsMessage([
      {
        id: "a1",
        filePath: "src/app.ts",
        startLine: 12,
        endLine: 12,
        quotedLines: ["const x = 1;"],
        comment: "Rename x to retryCount",
      },
      {
        id: "a2",
        filePath: "crates/core/src/lib.rs",
        startLine: 40,
        endLine: 47,
        quotedLines: ["l1", "l2", "l3", "l4", "l5", "l6", "l7"],
        comment: "Extract helper function",
      },
    ]);

    assert.equal(
      msg,
      [
        "src/app.ts:12",
        "> const x = 1;",
        "Rename x to retryCount",
        "",
        "crates/core/src/lib.rs:40-47",
        "> l1",
        "> l2",
        "> l3",
        "> l4",
        "> l5",
        "Extract helper function",
      ].join("\n"),
    );

    // Empty/blank annotations are omitted cleanly
    assert.equal(
      formatReviewAnnotationsMessage([
        {
          id: "a3",
          filePath: "   ",
          startLine: 1,
          endLine: 1,
          quotedLines: ["abc"],
          comment: "ignored",
        },
        {
          id: "a4",
          filePath: "foo.ts",
          startLine: 1,
          endLine: 1,
          quotedLines: ["abc"],
          comment: "   ",
        },
      ]),
      "",
    );

    // P0: resolveEffectiveCheckpointId matches backend scope (checkpoints are newest-first DESC)
    const cpsDesc = [
      { id: "cp-safety-latest", label: "pre-rollback:t2" },
      { id: "cp-turn-2", label: "Turn 2" },
      { id: "cp-turn-1", label: "Turn 1" },
      { id: "cp-safety-oldest", label: "pre-rollback:init" },
    ];
    assert.equal(
      resolveEffectiveCheckpointId("conversation", cpsDesc, "cp-turn-2"),
      "cp-turn-1",
      "conversation scope must resolve oldest non-pre-rollback checkpoint",
    );
    assert.equal(
      resolveEffectiveCheckpointId("this_turn", cpsDesc, null),
      "cp-turn-2",
      "this_turn scope without explicit selection resolves newest non-pre-rollback checkpoint",
    );
    assert.equal(
      resolveEffectiveCheckpointId("this_turn", cpsDesc, "cp-turn-1"),
      "cp-turn-1",
      "this_turn scope honors explicit checkpoint selection",
    );
    assert.equal(
      resolveEffectiveCheckpointId(
        "conversation",
        [{ id: "only-safety", label: "pre-rollback:x" }],
        null,
      ),
      null,
      "safety snapshots do not replace the review base or hide unreviewed changes",
    );
    assert.equal(resolveEffectiveCheckpointId("conversation", [], null), null);
    assert.equal(
      resolveEffectiveCheckpointId("working_tree", cpsDesc, "cp-turn-2"),
      null,
      "working_tree scope compares HEAD against working tree and binds no single checkpoint",
    );
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

test("[M21 #5] SplitWorkspace mounts fanoutBar strictly inside Review tab with empty:hidden and Fanout launches Review tab", async () => {
  const uiOutDir = path.resolve(".test-cache-card55-split-fanout");
  try {
    const mod = await bundleHarness(
      uiOutDir,
      "card55-split-fanout-harness",
      [
        `export { SplitWorkspace, FANOUT_LAUNCH_TAB } from "@/app/SplitWorkspace";`,
        `export { FanoutComparisonBar } from "@/features/fanout/FanoutComparisonBar";`,
        `export { I18nProvider } from "@/core/i18n";`,
      ],
      { liveZustand: true },
    );

    assert.equal(
      mod.FANOUT_LAUNCH_TAB,
      "review",
      "FanoutLauncherModal onStarted must open the R4 Review tab",
    );

    const sharedProps = {
      open: true,
      isOverlay: false,
      widthPx: 520,
      isDragging: false,
      resolvedTheme: "dark",
      onTabChange: () => {},
      onClose: () => {},
      spaces: [],
      activeSpaceId: null,
      onSelectSpace: () => {},
      onAllocateSpace: async () => {},
      onReleaseSpace: async () => {},
      onRunBrowserActions: async () => null,
      lastExecResult: null,
      artifact: null,
      pendingApprovals: [],
      onResolveApproval: () => {},
    };

    const emptyReviewHtml = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        null,
        React.createElement(mod.SplitWorkspace, {
          ...sharedProps,
          tab: "review",
          fanoutBar: React.createElement(mod.FanoutComparisonBar, {
            conversationId: null,
          }),
        }),
      ),
    );

    const reviewIdx = emptyReviewHtml.indexOf('data-split-tab="review"');
    const slotIdx = emptyReviewHtml.indexOf("data-fanout-bar-slot");
    assert.ok(reviewIdx > 0, "review tab container must render");
    assert.ok(
      slotIdx > reviewIdx,
      "fanoutBar slot must be mounted inside data-split-tab=review, never above the shared tab stack",
    );
    assert.match(
      emptyReviewHtml,
      /data-fanout-bar-slot=""[^>]*empty:hidden[^>]*><\/div>/,
      "fanoutBar wrapper must carry empty:hidden and collapse to empty when FanoutComparisonBar returns null",
    );

    const terminalHtml = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        null,
        React.createElement(mod.SplitWorkspace, {
          ...sharedProps,
          tab: "terminal",
          fanoutBar: React.createElement(
            "div",
            { "data-test-fanout": "active" },
            "candidates",
          ),
        }),
      ),
    );
    const termReviewIdx = terminalHtml.indexOf('data-split-tab="review"');
    const termFanoutIdx = terminalHtml.indexOf('data-test-fanout="active"');
    assert.ok(
      termReviewIdx > 0 && termFanoutIdx > termReviewIdx,
      "active fanoutBar must stay inside the hidden review tab while terminal tab is active",
    );
    assert.match(
      terminalHtml,
      /aria-hidden="true"[^>]*data-split-tab="review"[^>]*pointer-events-none/,
      "review tab (including fanoutBar) must be aria-hidden & pointer-events-none when another tab is active",
    );

    const activeReviewHtml = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        null,
        React.createElement(mod.SplitWorkspace, {
          ...sharedProps,
          tab: "review",
          fanoutBar: React.createElement(
            "div",
            { "data-test-fanout": "active" },
            "candidates",
          ),
        }),
      ),
    );
    assert.match(
      activeReviewHtml,
      /aria-hidden="false"[^>]*data-split-tab="review"[^>]*pointer-events-auto/,
      "review tab must be visible and interactive when tab=review",
    );
    assert.match(activeReviewHtml, /data-test-fanout="active"/);
  } finally {
    await rm(uiOutDir, { recursive: true, force: true });
  }
});
