import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { rm } from "node:fs/promises";
import { bundleAndImport } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-card55-review");

test("R4 formatReviewAnnotationsMessage formats single-line and range annotations and caps quotes at 5 lines", async () => {
  try {
    const {
      formatReviewAnnotationsMessage,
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
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
